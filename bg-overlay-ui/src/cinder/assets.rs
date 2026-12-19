use super::config::CinderConfig;
use super::models::{CombatSide, LiveSimPayload, MatchRecord, Minion, find_card};
use super::patch_notes::{HistoricalCardSnapshot, historical_card_for_build};
use super::theme::{
    ACCENT_CORAL, BG_BLACK, Palette, hs_rules, hs_rules_bold, hs_title, mono, sans, sans_bold,
};
use crate::hdt_overlay::assets::OverlayAssets;
use crate::i18n::{
    Language, blizzard_card_url, current_lang, hsjson_card_image_url, hsjson_render_paths,
    keyword_label, race_label, render_cache_filename, t, tr,
};
use eframe::egui::{
    self, Align2, Color32, ColorImage, CornerRadius, FontId, Id, Mesh, Order, Pos2, Rect, Sense,
    Shape, Stroke, StrokeKind, TextureHandle, TextureId, Vec2, ViewportId, epaint::TextShape,
};
use image::{RgbaImage, imageops::FilterType};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::SystemTime,
};

const MAX_HOVER_CARDS: usize = 4;
const MAX_PORTRAIT_CACHE: usize = 192;
const MAX_MODIFIER_TILES: usize = 256;
const MAX_HERO_PORTRAITS: usize = 96;
const MAX_PORTRAIT_PENDING: usize = 64;
const MAX_TILE_PENDING: usize = 64;
const MAX_HERO_PENDING: usize = 32;
const WARM_MATCH_LIMIT: usize = 16;
const WARM_HERO_CAP: usize = 48;
const WARM_PORTRAIT_CAP: usize = 128;
const WARM_TILE_CAP: usize = 96;
const WARM_HERO_INFLIGHT: usize = 20;
const WARM_PORTRAIT_INFLIGHT: usize = 48;
const WARM_TILE_INFLIGHT: usize = 48;
const REQUEST_CHANNEL_CAP: usize = 256;
const DECODED_CHANNEL_CAP: usize = 512;
const NET_POOL_WORKERS: usize = 4;
const PORTRAIT_MAX_W: u32 = 144;
const PORTRAIT_MAX_H: u32 = 188;
const TILE_MAX_SIZE: u32 = 96;
const RENDER_MAX_W: u32 = 340;
const GOLDEN_CARD_W: f32 = 236.0;
const GOLDEN_CARD_ASPECT: f32 = 650.0 / 420.0;
const MAX_READ_BYTES: usize = 4 * 1024 * 1024;
const MAX_DISK_CACHE_BYTES: u64 = 50 * 1024 * 1024;
const DISK_LRU_TOUCH_AGE: std::time::Duration = std::time::Duration::from_secs(60);

const ELITE_IDS: &[&str] = &[
    "BGS_041", "BG21_015", "BG23_013", "BG23_318", "BG24_005", "BG25_354", "BG26_157", "BG27_513",
    "BG27_514", "BG28_583", "BG29_815", "BG31_176", "BG31_812", "BG33_240", "BG33_371", "BG33_823",
    "BG33_828", "BG34_320", "BG35_883",
];

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum UiLayer {
    BorderNormal,
    BorderGolden,
    Taunt,
    TauntGolden,
    Reborn,
    RebornGolden,
    Shield,
    Venomous,
    Deathrattle,
    TokenRally,
    TokenPoisonous,
    Tier1,
    Tier2,
    Tier3,
    Tier4,
    Tier5,
    Tier6,
    Tier7,
    TrinketFrame,
    HeroPowerFrame,
    BgCoin,
    HeroArmor,
    HeroHealth,
    FrameNormal,
    BasePremium,
    FramePremium,
    ElitePremium,
    NameNormal,
    NamePremium,
    AttackNormal,
    AttackPremium,
    HealthNormal,
    HealthPremium,
    RaceNormal,
    RacePremium,
}

const TIERS: [UiLayer; 7] = [
    UiLayer::Tier1,
    UiLayer::Tier2,
    UiLayer::Tier3,
    UiLayer::Tier4,
    UiLayer::Tier5,
    UiLayer::Tier6,
    UiLayer::Tier7,
];

const UI_LAYER_FILES: &[(UiLayer, &str)] = &[
    (UiLayer::BorderNormal, "tokens/minion-border.png"),
    (UiLayer::BorderGolden, "tokens/minion-border-golden.png"),
    (UiLayer::Taunt, "tokens/minion-taunt.png"),
    (UiLayer::TauntGolden, "tokens/minion-taunt-golden.png"),
    (UiLayer::Reborn, "tokens/minion-reborn.png"),
    (UiLayer::RebornGolden, "tokens/minion-reborn-golden.png"),
    (UiLayer::Shield, "tokens/minion-divine-shield.png"),
    (UiLayer::Venomous, "tokens/minion-venomous.png"),
    (UiLayer::Deathrattle, "tokens/minion-deathrattle.png"),
    (UiLayer::TokenRally, "tokens/minion-rally.png"),
    (UiLayer::TokenPoisonous, "tokens/minion-poisonous.png"),
    (UiLayer::Tier1, "tokens/tier-1.png"),
    (UiLayer::Tier2, "tokens/tier-2.png"),
    (UiLayer::Tier3, "tokens/tier-3.png"),
    (UiLayer::Tier4, "tokens/tier-4.png"),
    (UiLayer::Tier5, "tokens/tier-5.png"),
    (UiLayer::Tier6, "tokens/tier-6.png"),
    (UiLayer::Tier7, "tokens/tier-7.png"),
    (UiLayer::TrinketFrame, "tokens/trinket-frame.png"),
    (UiLayer::HeroPowerFrame, "tokens/hero-power-frame.png"),
    (UiLayer::BgCoin, "tokens/bg-coin.png"),
    (UiLayer::HeroArmor, "tokens/hero-armor.png"),
    (UiLayer::HeroHealth, "tokens/hero-health.png"),
    (UiLayer::FrameNormal, "cards/card-frame-minion-neutral.png"),
    (UiLayer::BasePremium, "cards/card-base-minion-premium.png"),
    (
        UiLayer::FramePremium,
        "cards/card-frame-minion-premium-neutral.png",
    ),
    (UiLayer::ElitePremium, "cards/card-elite-minion-premium.png"),
    (UiLayer::NameNormal, "cards/card-name-banner-minion.png"),
    (
        UiLayer::NamePremium,
        "cards/card-name-banner-minion-premium.png",
    ),
    (UiLayer::AttackNormal, "cards/card-attack-minion.png"),
    (
        UiLayer::AttackPremium,
        "cards/card-attack-minion-premium.png",
    ),
    (UiLayer::HealthNormal, "cards/card-health.png"),
    (UiLayer::HealthPremium, "cards/card-health-premium.png"),
    (UiLayer::RaceNormal, "cards/card-race-banner.png"),
    (UiLayer::RacePremium, "cards/card-race-banner-premium.png"),
];

#[derive(Deserialize)]
struct TokenPortraitEntry {
    name: String,
    tier: Option<u8>,
    portrait: Option<[u64; 2]>,
}

#[derive(Clone, Copy)]
enum PortraitSource {
    HighRes([u64; 2]),
    Overlay([u64; 2]),
    TokenFallback([u64; 2]),
}

enum DecodeReq {
    Portrait {
        key: String,
        candidates: Vec<String>,
        name: String,
    },
    UnityCard {
        key: String,
        candidates: Vec<String>,
        allow_local: bool,
    },
    ModifierCard {
        key: String,
        candidates: Vec<String>,
        allow_local: bool,
    },
    SquareTile {
        key: String,
        candidates: Vec<String>,
    },
    HeroPortrait {
        key: String,
        candidates: Vec<String>,
    },
}

enum NetFetchReq {
    Portrait {
        key: String,
        candidates: Vec<String>,
    },
    SquareTile {
        key: String,
        candidates: Vec<String>,
    },
    UnityCard {
        key: String,
        candidates: Vec<String>,
    },
    ModifierCard {
        key: String,
        candidates: Vec<String>,
    },
    HeroPortrait {
        key: String,
        candidates: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FetchFailKind {
    NotFound,
    Network,
}

enum DecodedAsset {
    TokenEntries(Arc<HashMap<String, TokenPortraitEntry>>),
    UiLayer(UiLayer, ColorImage),
    Portrait(String, Option<ColorImage>, Option<(String, FetchFailKind)>),
    UnityCard(String, Option<ColorImage>, Option<(String, FetchFailKind)>),
    ModifierCard(String, Option<ColorImage>, Option<(String, FetchFailKind)>),
    SquareTile(String, Option<ColorImage>, Option<(String, FetchFailKind)>),
    HeroPortrait(String, Option<ColorImage>, Option<(String, FetchFailKind)>),
}

pub struct HeroDisplayInfo {
    #[cfg_attr(not(test), allow(dead_code))]
    pub base_id: String,
    pub base_name: String,
    pub skin_name: Option<String>,
    pub hero_power_id: Option<String>,
    pub hero_power_name: Option<String>,
    pub hero_power_text: Option<String>,
}

struct CachedTex {
    texture: Option<TextureHandle>,
    last_used: u64,
}

/// Unified visual asset manager shared between Companion and Overlay viewports.
///
/// Wraps `OverlayAssets` for the live in-game HUD and lazily seeks into disk `.bin`
/// packs (`overlay/portraits`, `overlay/bgs_cards`, `card_portraits`, `bgs_renders`,
/// `modifier_cards`, `modifier_tiles`, `tokens/portraits`) on 1 fast local worker
/// thread, forwarding local misses to a 4-thread Keep-Alive WinHTTP pool with strict
/// GPU LRU caps (`MAX_HOVER_CARDS = 4`, `MAX_PORTRAIT_CACHE = 192`, `MAX_MODIFIER_TILES = 256`).
pub struct SharedAssets {
    pub overlay: OverlayAssets,
    cards: Arc<Vec<bg_card_db::Card>>,
    card_texts: Arc<HashMap<String, String>>,
    card_index: HashMap<String, usize>,
    dbf_index: HashMap<u32, usize>,
    token_entries: Arc<HashMap<String, TokenPortraitEntry>>,
    locale: Arc<AtomicU8>,
    requests: SyncSender<DecodeReq>,
    decoded: Receiver<DecodedAsset>,
    portrait_pending: HashSet<String>,
    unity_pending: HashSet<String>,
    modifier_card_pending: HashSet<String>,
    tile_pending: HashSet<String>,
    hero_portrait_pending: HashSet<String>,
    warm_heroes: VecDeque<String>,
    warm_portraits: VecDeque<(String, String)>,
    warm_tiles: VecDeque<String>,
    failed_ids: HashSet<String>,
    network_failed_ids: HashSet<String>,
    logged_failures: HashSet<String>,
    prev_visible_keys: HashSet<String>,
    curr_visible_keys: HashSet<String>,
    ui_layers: HashMap<UiLayer, TextureHandle>,
    portraits: HashMap<String, CachedTex>,
    hover_cards: HashMap<String, CachedTex>,
    square_tiles: HashMap<String, CachedTex>,
    hero_portraits: HashMap<String, CachedTex>,
    clock: u64,
}

impl SharedAssets {
    pub fn new(
        ctx: egui::Context,
        cards: Arc<Vec<bg_card_db::Card>>,
        card_texts: Arc<HashMap<String, String>>,
    ) -> Self {
        let overlay = OverlayAssets::new(ctx.clone());

        let mut card_index = HashMap::with_capacity(cards.len());
        let mut dbf_index = HashMap::with_capacity(cards.len());
        for (idx, card) in cards.iter().enumerate() {
            card_index.insert(card.id.clone(), idx);
            if card.dbf_id > 0 {
                dbf_index.insert(card.dbf_id, idx);
            }
        }

        let (requests, incoming) = sync_channel::<DecodeReq>(REQUEST_CHANNEL_CAP);
        let (ready, decoded) = sync_channel::<DecodedAsset>(DECODED_CHANNEL_CAP);
        let (net_tx, net_rx) = sync_channel::<NetFetchReq>(REQUEST_CHANNEL_CAP);
        let net_rx = Arc::new(Mutex::new(net_rx));
        let worker_cache_dir = resolve_bgs_cache_dir();
        let locale = Arc::new(AtomicU8::new(current_lang().to_u8()));

        for _ in 0..NET_POOL_WORKERS {
            let rx = Arc::clone(&net_rx);
            let net_ready = ready.clone();
            let net_ctx = ctx.clone();
            let cache_dir = worker_cache_dir.clone();
            let net_locale = Arc::clone(&locale);
            thread::spawn(move || {
                let mut client = WinHttpPoolClient::new("art.hearthstonejson.com");
                loop {
                    let req = {
                        let Ok(guard) = rx.lock() else {
                            break;
                        };
                        match guard.recv() {
                            Ok(r) => r,
                            Err(_) => break,
                        }
                    };
                    let lang = Language::from_u8(net_locale.load(Ordering::Relaxed));
                    let msg = match req {
                        NetFetchReq::Portrait { key, candidates } => {
                            let (img, failed_url) = fetch_portrait_with_cache(
                                &mut client,
                                cache_dir.as_deref(),
                                &candidates,
                                true,
                            );
                            DecodedAsset::Portrait(key, img, failed_url)
                        }
                        NetFetchReq::SquareTile { key, candidates } => {
                            let (img, failed_url) = fetch_portrait_with_cache(
                                &mut client,
                                cache_dir.as_deref(),
                                &candidates,
                                false,
                            );
                            DecodedAsset::SquareTile(key, img, failed_url)
                        }
                        NetFetchReq::UnityCard { key, candidates } => {
                            let (img, failed_url) = fetch_render_with_cache(
                                &mut client,
                                cache_dir.as_deref(),
                                &candidates,
                                lang,
                            );
                            DecodedAsset::UnityCard(key, img, failed_url)
                        }
                        NetFetchReq::ModifierCard { key, candidates } => {
                            let (img, failed_url) = fetch_render_with_cache(
                                &mut client,
                                cache_dir.as_deref(),
                                &candidates,
                                lang,
                            );
                            DecodedAsset::ModifierCard(key, img, failed_url)
                        }
                        NetFetchReq::HeroPortrait { key, candidates } => {
                            let (img, failed_url) = fetch_hero_portrait_with_cache(
                                &mut client,
                                cache_dir.as_deref(),
                                &candidates,
                            );
                            DecodedAsset::HeroPortrait(key, img, failed_url)
                        }
                    };
                    if net_ready.send(msg).is_err() {
                        break;
                    }
                    request_ui_repaint(&net_ctx);
                }
            });
        }

        let decode_locale = Arc::clone(&locale);
        thread::spawn(move || {
            let publish = |msg: DecodedAsset, wake: bool| {
                let sent = ready.send(msg).is_ok();
                if sent && wake {
                    request_ui_repaint(&ctx);
                }
                sent
            };

            let worker_assets_dir = resolve_assets_dir();
            let root = worker_assets_dir.as_deref();
            let token_entries = Arc::new(load_asset_index::<TokenPortraitEntry>(
                root,
                "tokens/portraits.json",
            ));
            let mut token_by_name = HashMap::new();
            let mut sorted_tokens: Vec<_> = token_entries.iter().collect();
            sorted_tokens.sort_unstable_by_key(|(id, _)| *id);
            for (_, entry) in sorted_tokens {
                if let Some(range) = entry.portrait {
                    token_by_name.entry(entry.name.as_str()).or_insert(range);
                }
            }
            if !publish(DecodedAsset::TokenEntries(Arc::clone(&token_entries)), true) {
                return;
            }
            let hires_ranges = load_asset_index::<[u64; 2]>(root, "cards/card_portraits.json");
            let overlay_portrait_ranges =
                load_asset_index::<[u64; 2]>(root, "overlay/portraits.json");
            let bgs_ranges = load_asset_index::<[u64; 2]>(root, "cards/bgs_renders.json");
            let overlay_bgs_ranges = load_asset_index::<[u64; 2]>(root, "overlay/bgs_cards.json");
            let modifier_tile_ranges =
                load_asset_index::<[u64; 2]>(root, "cards/modifier_tiles.json");
            let modifier_card_ranges =
                load_asset_index::<[u64; 2]>(root, "cards/modifier_cards.json");

            if let Some(root) = root {
                for &(layer, rel) in UI_LAYER_FILES {
                    if let Ok(bytes) = fs::read(root.join(rel))
                        && let Some(ci) = decode_png_rgba(&bytes, false)
                        && !publish(DecodedAsset::UiLayer(layer, ci), false)
                    {
                        return;
                    }
                }
                request_ui_repaint(&ctx);
            }

            let mut hires_file = worker_assets_dir
                .as_deref()
                .and_then(|d| File::open(d.join("cards/card_portraits.bin")).ok());
            let mut overlay_port_file = worker_assets_dir
                .as_deref()
                .and_then(|d| File::open(d.join("overlay/portraits.bin")).ok());
            let mut token_file = worker_assets_dir
                .as_deref()
                .and_then(|d| File::open(d.join("tokens/portraits.bin")).ok());
            let mut bgs_file = worker_assets_dir
                .as_deref()
                .and_then(|d| File::open(d.join("cards/bgs_renders.bin")).ok());
            let mut overlay_bgs_file = worker_assets_dir
                .as_deref()
                .and_then(|d| File::open(d.join("overlay/bgs_cards.bin")).ok());
            let mut mod_card_file = worker_assets_dir
                .as_deref()
                .and_then(|d| File::open(d.join("cards/modifier_cards.bin")).ok());
            let mut mod_tile_file = worker_assets_dir
                .as_deref()
                .and_then(|d| File::open(d.join("cards/modifier_tiles.bin")).ok());

            for req in incoming {
                match req {
                    DecodeReq::Portrait {
                        key,
                        candidates,
                        name,
                    } => {
                        let source = candidates
                            .iter()
                            .find_map(|id| hires_ranges.get(id).copied())
                            .map(PortraitSource::HighRes)
                            .or_else(|| {
                                candidates
                                    .iter()
                                    .find_map(|id| overlay_portrait_ranges.get(id).copied())
                                    .map(PortraitSource::Overlay)
                            })
                            .or_else(|| {
                                candidates
                                    .iter()
                                    .find_map(|id| {
                                        token_entries.get(id).and_then(|entry| entry.portrait)
                                    })
                                    .or_else(|| token_by_name.get(name.as_str()).copied())
                                    .map(PortraitSource::TokenFallback)
                            });
                        let img = source
                            .and_then(|src| match src {
                                PortraitSource::HighRes([s, e]) => hires_file
                                    .as_mut()
                                    .and_then(|f| read_range(f, s, e))
                                    .and_then(|b| decode_portrait_image(&b, false, true)),
                                PortraitSource::Overlay([s, e]) => overlay_port_file
                                    .as_mut()
                                    .and_then(|f| read_range(f, s, e))
                                    .and_then(|b| decode_portrait_image(&b, false, true)),
                                PortraitSource::TokenFallback([s, e]) => token_file
                                    .as_mut()
                                    .and_then(|f| read_range(f, s, e))
                                    .and_then(|b| decode_portrait_image(&b, true, true)),
                            })
                            .or_else(|| {
                                try_local_cache_portrait(
                                    worker_cache_dir.as_deref(),
                                    &candidates,
                                    true,
                                )
                            });
                        if img.is_some() {
                            if !publish(DecodedAsset::Portrait(key, img, None), true) {
                                return;
                            }
                        } else if net_tx
                            .try_send(NetFetchReq::Portrait {
                                key: key.clone(),
                                candidates,
                            })
                            .is_err()
                            && !publish(DecodedAsset::Portrait(key, None, None), true)
                        {
                            return;
                        }
                    }
                    DecodeReq::UnityCard {
                        key,
                        candidates,
                        allow_local,
                    } => {
                        let img = allow_local
                            .then(|| {
                                candidates
                                    .iter()
                                    .find_map(|id| overlay_bgs_ranges.get(id).copied())
                            })
                            .flatten()
                            .and_then(|[s, e]| {
                                overlay_bgs_file.as_mut().and_then(|f| read_range(f, s, e))
                            })
                            .and_then(|b| decode_card_render_png(&b))
                            .or_else(|| {
                                if !allow_local {
                                    return None;
                                }
                                let [s, e] = candidates
                                    .iter()
                                    .find_map(|id| bgs_ranges.get(id).copied())?;
                                let bytes = bgs_file.as_mut().and_then(|f| read_range(f, s, e))?;
                                decode_card_render_png(&bytes)
                            })
                            .or_else(|| {
                                let lang = Language::from_u8(decode_locale.load(Ordering::Relaxed));
                                try_local_cache_render(
                                    worker_cache_dir.as_deref(),
                                    &candidates,
                                    lang,
                                )
                            });
                        if img.is_some() {
                            if !publish(DecodedAsset::UnityCard(key, img, None), true) {
                                return;
                            }
                        } else if net_tx
                            .try_send(NetFetchReq::UnityCard {
                                key: key.clone(),
                                candidates,
                            })
                            .is_err()
                            && !publish(DecodedAsset::UnityCard(key, None, None), true)
                        {
                            return;
                        }
                    }
                    DecodeReq::ModifierCard {
                        key,
                        candidates,
                        allow_local,
                    } => {
                        let img = allow_local
                            .then(|| {
                                candidates
                                    .iter()
                                    .find_map(|id| modifier_card_ranges.get(id).copied())
                            })
                            .flatten()
                            .and_then(|[s, e]| {
                                mod_card_file.as_mut().and_then(|f| read_range(f, s, e))
                            })
                            .and_then(|b| decode_card_render_png(&b))
                            .or_else(|| {
                                let lang = Language::from_u8(decode_locale.load(Ordering::Relaxed));
                                try_local_cache_render(
                                    worker_cache_dir.as_deref(),
                                    &candidates,
                                    lang,
                                )
                            });
                        if img.is_some() {
                            if !publish(DecodedAsset::ModifierCard(key, img, None), true) {
                                return;
                            }
                        } else if net_tx
                            .try_send(NetFetchReq::ModifierCard {
                                key: key.clone(),
                                candidates,
                            })
                            .is_err()
                            && !publish(DecodedAsset::ModifierCard(key, None, None), true)
                        {
                            return;
                        }
                    }
                    DecodeReq::SquareTile { key, candidates } => {
                        let img = candidates
                            .iter()
                            .find_map(|id| modifier_tile_ranges.get(id).copied())
                            .and_then(|[s, e]| {
                                mod_tile_file.as_mut().and_then(|f| read_range(f, s, e))
                            })
                            .and_then(|b| decode_portrait_image(&b, false, false))
                            .or_else(|| {
                                try_local_cache_portrait(
                                    worker_cache_dir.as_deref(),
                                    &candidates,
                                    false,
                                )
                            });
                        if img.is_some() {
                            if !publish(DecodedAsset::SquareTile(key, img, None), true) {
                                return;
                            }
                        } else if net_tx
                            .try_send(NetFetchReq::SquareTile {
                                key: key.clone(),
                                candidates,
                            })
                            .is_err()
                            && !publish(DecodedAsset::SquareTile(key, None, None), true)
                        {
                            return;
                        }
                    }
                    DecodeReq::HeroPortrait { key, candidates } => {
                        if let Some(img) =
                            try_local_cache_hero_portrait(worker_cache_dir.as_deref(), &candidates)
                        {
                            if !publish(DecodedAsset::HeroPortrait(key, Some(img), None), true) {
                                return;
                            }
                        } else if net_tx
                            .try_send(NetFetchReq::HeroPortrait {
                                key: key.clone(),
                                candidates,
                            })
                            .is_err()
                            && !publish(DecodedAsset::HeroPortrait(key, None, None), true)
                        {
                            return;
                        }
                    }
                }
            }
        });

        Self {
            overlay,
            cards,
            card_texts,
            card_index,
            dbf_index,
            token_entries: Arc::default(),
            locale,
            requests,
            decoded,
            portrait_pending: HashSet::new(),
            unity_pending: HashSet::new(),
            modifier_card_pending: HashSet::new(),
            tile_pending: HashSet::new(),
            hero_portrait_pending: HashSet::new(),
            warm_heroes: VecDeque::new(),
            warm_portraits: VecDeque::new(),
            warm_tiles: VecDeque::new(),
            failed_ids: HashSet::new(),
            network_failed_ids: HashSet::new(),
            logged_failures: HashSet::new(),
            prev_visible_keys: HashSet::new(),
            curr_visible_keys: HashSet::new(),
            ui_layers: HashMap::new(),
            portraits: HashMap::new(),
            hover_cards: HashMap::new(),
            square_tiles: HashMap::new(),
            hero_portraits: HashMap::new(),
            clock: 0,
        }
    }

    pub fn set_cards(
        &mut self,
        cards: Arc<Vec<bg_card_db::Card>>,
        card_texts: Arc<HashMap<String, String>>,
    ) {
        let mut card_index = HashMap::with_capacity(cards.len());
        let mut dbf_index = HashMap::with_capacity(cards.len());
        for (idx, card) in cards.iter().enumerate() {
            card_index.insert(card.id.clone(), idx);
            if card.dbf_id > 0 {
                dbf_index.insert(card.dbf_id, idx);
            }
        }
        self.cards = cards;
        self.card_texts = card_texts;
        self.card_index = card_index;
        self.dbf_index = dbf_index;
        self.failed_ids.clear();
        self.network_failed_ids.clear();
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        self.overlay.poll(ctx);
        while let Ok(item) = self.decoded.try_recv() {
            match item {
                DecodedAsset::TokenEntries(entries) => self.token_entries = entries,
                DecodedAsset::UiLayer(layer, ci) => {
                    self.ui_layers.insert(
                        layer,
                        ctx.load_texture("cinder-ui-layer", ci, egui::TextureOptions::LINEAR),
                    );
                }
                DecodedAsset::Portrait(id, pixels, failure) => {
                    self.portrait_pending.remove(&id);
                    self.record_art_outcome(&id, pixels.is_some(), failure.as_ref());
                    let texture = pixels.map(|ci| {
                        ctx.load_texture(
                            format!("cinder-portrait-{id}"),
                            ci,
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    self.portraits.insert(
                        id,
                        CachedTex {
                            texture,
                            last_used: self.clock,
                        },
                    );
                    evict_lru(&mut self.portraits, MAX_PORTRAIT_CACHE);
                }
                DecodedAsset::UnityCard(id, pixels, failure) => {
                    self.unity_pending.remove(&id);
                    self.record_art_outcome(&id, pixels.is_some(), failure.as_ref());
                    let texture = pixels.map(|ci| {
                        ctx.load_texture(
                            format!("cinder-bgs-{id}"),
                            ci,
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    self.hover_cards.insert(
                        format!("bgs:{id}"),
                        CachedTex {
                            texture,
                            last_used: self.clock,
                        },
                    );
                    evict_lru(&mut self.hover_cards, MAX_HOVER_CARDS);
                }
                DecodedAsset::ModifierCard(id, pixels, failure) => {
                    self.modifier_card_pending.remove(&id);
                    self.record_art_outcome(&id, pixels.is_some(), failure.as_ref());
                    let texture = pixels.map(|ci| {
                        ctx.load_texture(
                            format!("cinder-mod-card-{id}"),
                            ci,
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    self.hover_cards.insert(
                        format!("mod:{id}"),
                        CachedTex {
                            texture,
                            last_used: self.clock,
                        },
                    );
                    evict_lru(&mut self.hover_cards, MAX_HOVER_CARDS);
                }
                DecodedAsset::SquareTile(id, pixels, failure) => {
                    self.tile_pending.remove(&id);
                    self.record_art_outcome(&id, pixels.is_some(), failure.as_ref());
                    let texture = pixels.map(|ci| {
                        ctx.load_texture(
                            format!("cinder-tile-{id}"),
                            ci,
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    self.square_tiles.insert(
                        id,
                        CachedTex {
                            texture,
                            last_used: self.clock,
                        },
                    );
                    evict_lru(&mut self.square_tiles, MAX_MODIFIER_TILES);
                }
                DecodedAsset::HeroPortrait(id, pixels, failure) => {
                    self.hero_portrait_pending.remove(&id);
                    let outcome_key = format!("hero:{id}");
                    self.record_art_outcome(&outcome_key, pixels.is_some(), failure.as_ref());
                    let texture = pixels.map(|ci| {
                        ctx.load_texture(
                            format!("cinder-hero-port-{id}"),
                            ci,
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    self.hero_portraits.insert(
                        id,
                        CachedTex {
                            texture,
                            last_used: self.clock,
                        },
                    );
                    evict_lru(&mut self.hero_portraits, MAX_HERO_PORTRAITS);
                }
            }
        }
        self.pump_warm_queue();
    }

    pub fn begin_frame(&mut self) {
        std::mem::swap(&mut self.prev_visible_keys, &mut self.curr_visible_keys);
        self.curr_visible_keys.clear();
    }

    fn mark_visible_key(&mut self, card_id: &str) {
        let key = canonical_art_key(card_id);
        if !key.is_empty() {
            self.curr_visible_keys.insert(key);
        }
    }

    fn mark_visible_raw_key(&mut self, key: &str) {
        if !key.is_empty() {
            self.curr_visible_keys.insert(key.to_owned());
        }
    }

    pub fn failed_art_count(&self) -> usize {
        let visible = if !self.curr_visible_keys.is_empty() {
            &self.curr_visible_keys
        } else {
            &self.prev_visible_keys
        };
        visible
            .iter()
            .filter(|k| self.network_failed_ids.contains(*k))
            .count()
    }

    pub fn retry_failed_art(&mut self) {
        self.failed_ids.clear();
        self.network_failed_ids.clear();
        self.logged_failures.clear();
        self.portraits.retain(|_, v| v.texture.is_some());
        self.square_tiles.retain(|_, v| v.texture.is_some());
        self.hover_cards.retain(|_, v| v.texture.is_some());
        self.hero_portraits.retain(|_, v| v.texture.is_some());
    }

    pub fn trim_companion_textures(&mut self) {
        // Only drop ephemeral hover tooltips on minimize; keep LRU-bounded portraits,
        // hero portraits, and modifier tiles warm so unminimizing never reloads card art.
        self.hover_cards.clear();
    }

    pub fn trim_overlay_textures(&mut self) {
        self.overlay.trim_ephemeral_textures();
    }

    fn is_non_art_enchantment_id(&self, key: &str) -> bool {
        if let Some(card) = self.lookup_card(key) {
            return card.kind.eq_ignore_ascii_case("ENCHANTMENT");
        }
        key.ends_with("pe")
            || key.ends_with("Ench")
            || key.ends_with("_PlayerE")
            || key.ends_with("Watcher")
    }

    fn record_art_outcome(
        &mut self,
        id: &str,
        ok: bool,
        failure: Option<&(String, FetchFailKind)>,
    ) {
        if ok {
            self.failed_ids.remove(id);
            self.network_failed_ids.remove(id);
            return;
        }
        self.failed_ids.insert(id.to_owned());
        if let Some((url, FetchFailKind::Network)) = failure
            && !self.is_non_art_enchantment_id(id)
        {
            self.network_failed_ids.insert(id.to_owned());
            if self.logged_failures.insert(id.to_owned()) {
                eprintln!("[cinder][assets] network art failure for {id}: {url}");
            }
        }
    }

    pub fn cards(&self) -> &[bg_card_db::Card] {
        &self.cards
    }

    pub fn candidate_card_ids_with_catalog(&self, card_id: &str) -> Vec<String> {
        let mut out = candidate_card_ids(card_id);
        let base = base_card_id(card_id);
        for seed in [card_id, base] {
            if let Some(&idx) = self.card_index.get(seed)
                && let Some(card) = self.cards.get(idx)
                && let Some(ndbf) = card.normal_dbf_id
                && let Some(&nidx) = self.dbf_index.get(&ndbf)
                && let Some(normal) = self.cards.get(nidx)
            {
                for extra in candidate_card_ids(&normal.id) {
                    if !out.iter().any(|existing| existing == &extra) {
                        out.push(extra);
                    }
                }
            }
        }
        out
    }

    fn unity_art_key(card_id: &str, golden: bool) -> String {
        let base_key = canonical_art_key(card_id);
        if golden && !base_key.is_empty() {
            format!("{base_key}_triple")
        } else {
            base_key
        }
    }

    pub(crate) fn golden_render_candidates(&self, card_id: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut push_unique = |cand: String| {
            if !cand.is_empty() && !out.iter().any(|existing| existing == &cand) {
                out.push(cand);
            }
        };
        let card = self.lookup_card(card_id);
        let already_golden_id = !card_id.is_empty()
            && (card_id.ends_with("_G")
                || card.is_some_and(|c| c.id == card_id && c.normal_dbf_id.is_some()));
        if already_golden_id {
            push_unique(format!("{card_id}_triple"));
        }
        if let Some(card) = card
            && let Some(gdbf) = card.golden_dbf_id
            && let Some(&gidx) = self.dbf_index.get(&gdbf)
            && let Some(gcard) = self.cards.get(gidx)
        {
            push_unique(format!("{}_triple", gcard.id));
        }
        let base = canonical_art_key(card_id);
        if !base.is_empty() {
            push_unique(format!("{base}_G_triple"));
        }
        out
    }

    pub fn lookup_card(&self, card_id: &str) -> Option<&bg_card_db::Card> {
        for cand in self.candidate_card_ids_with_catalog(card_id) {
            if let Some(&idx) = self.card_index.get(cand.as_str())
                && let Some(card) = self.cards.get(idx)
            {
                return Some(card);
            }
        }
        None
    }

    pub fn base_hero_card(&self, hero_card_id: &str) -> Option<&bg_card_db::Card> {
        if hero_card_id.is_empty() {
            return None;
        }
        if let Some(&idx) = self.card_index.get(hero_card_id)
            && let Some(card) = self.cards.get(idx)
        {
            if let Some(parent_dbf) = card.hero_dbf_id
                && let Some(&pidx) = self.dbf_index.get(&parent_dbf)
                && let Some(parent) = self.cards.get(pidx)
            {
                return Some(parent);
            }
            let stripped = strip_skin_suffix(hero_card_id);
            if stripped != hero_card_id
                && let Some(&sidx) = self.card_index.get(stripped)
                && let Some(parent) = self.cards.get(sidx)
            {
                return Some(parent);
            }
            return Some(card);
        }
        let stripped = strip_skin_suffix(hero_card_id);
        if stripped != hero_card_id
            && let Some(&sidx) = self.card_index.get(stripped)
            && let Some(parent) = self.cards.get(sidx)
        {
            return Some(parent);
        }
        None
    }

    pub fn hero_display_info(&self, hero_card_id: &str, fallback_name: &str) -> HeroDisplayInfo {
        let base_card = self.base_hero_card(hero_card_id);
        let exact_card = self
            .card_index
            .get(hero_card_id)
            .and_then(|&idx| self.cards.get(idx));
        let base_id = base_card
            .map(|c| c.id.clone())
            .unwrap_or_else(|| strip_skin_suffix(hero_card_id).to_owned());
        let base_name = base_card
            .filter(|c| !c.name.is_empty())
            .map(|c| c.name.clone())
            .unwrap_or_else(|| fallback_name.to_owned());
        let skin_name = if let Some(exact) = exact_card
            && !exact.name.is_empty()
            && exact.name != base_name
        {
            Some(exact.name.clone())
        } else if !fallback_name.is_empty()
            && fallback_name != base_name
            && fallback_name != hero_card_id
            && !fallback_name.contains("_SKIN_")
        {
            Some(fallback_name.to_owned())
        } else {
            None
        };

        let hp_card = (!base_id.is_empty()).then(|| {
            let direct_p = format!("{base_id}p");
            let direct_hp = format!("{base_id}_HP");
            self.card_index
                .get(direct_p.as_str())
                .or_else(|| self.card_index.get(direct_hp.as_str()))
                .and_then(|&idx| self.cards.get(idx))
                .or_else(|| {
                    self.cards.iter().find(|c| {
                        c.kind.eq_ignore_ascii_case("HERO_POWER") && c.id.starts_with(&direct_p)
                    })
                })
        });
        let hp_card = hp_card.flatten();
        let hero_power_id = hp_card.map(|c| c.id.clone());
        let hero_power_name = hp_card
            .filter(|c| !c.name.is_empty())
            .map(|c| c.name.clone());
        let hero_power_text = hero_power_id.as_deref().and_then(|hp_id| {
            self.card_texts.get(hp_id).map(|raw| {
                clean_hs_card_text(raw)
                    .replace("<b>", "")
                    .replace("</b>", "")
                    .replace('\n', " ")
            })
        });

        HeroDisplayInfo {
            base_id,
            base_name,
            skin_name,
            hero_power_id,
            hero_power_name,
            hero_power_text,
        }
    }

    pub(crate) fn hero_portrait_candidates(&self, hero_card_id: &str) -> Vec<String> {
        let mut out = Vec::with_capacity(3);
        let mut push_unique = |cand: &str| {
            if !cand.is_empty() && !out.iter().any(|existing| existing == cand) {
                out.push(cand.to_owned());
            }
        };
        push_unique(hero_card_id);
        if let Some(base_card) = self.base_hero_card(hero_card_id) {
            push_unique(&base_card.id);
        }
        push_unique(strip_skin_suffix(hero_card_id));
        out
    }

    #[cfg(test)]
    pub(crate) fn inject_test_hero_textures(&mut self, ctx: &egui::Context, hero_card_id: &str) {
        self.clock += 1;
        let now = self.clock;
        let port_img = egui::ColorImage::filled([256, 272], Color32::from_rgb(160, 140, 120));
        let port_tex = ctx.load_texture(
            format!("test-hero-port-{hero_card_id}"),
            port_img,
            egui::TextureOptions::LINEAR,
        );
        self.hero_portraits.insert(
            hero_card_id.to_owned(),
            CachedTex {
                texture: Some(port_tex),
                last_used: now,
            },
        );
    }

    fn enqueue_hero_portrait(&mut self, hero_card_id: &str, max_pending: usize) -> bool {
        if hero_card_id.is_empty()
            || self.hero_portraits.contains_key(hero_card_id)
            || self.hero_portrait_pending.contains(hero_card_id)
            || self.hero_portrait_pending.len() >= max_pending
        {
            return false;
        }
        let candidates = self.hero_portrait_candidates(hero_card_id);
        if self
            .requests
            .try_send(DecodeReq::HeroPortrait {
                key: hero_card_id.to_owned(),
                candidates,
            })
            .is_ok()
        {
            self.hero_portrait_pending.insert(hero_card_id.to_owned());
            return true;
        }
        false
    }

    fn hero_portrait_tex(&mut self, hero_card_id: &str) -> Option<(TextureId, Vec2)> {
        if hero_card_id.is_empty() {
            return None;
        }
        let outcome_key = format!("hero:{hero_card_id}");
        self.mark_visible_raw_key(&outcome_key);
        self.clock += 1;
        let now = self.clock;
        if let Some(entry) = self.hero_portraits.get_mut(hero_card_id) {
            entry.last_used = now;
            return entry.texture.as_ref().map(|t| (t.id(), t.size_vec2()));
        }
        self.enqueue_hero_portrait(hero_card_id, MAX_HERO_PENDING);
        None
    }

    pub fn paint_hero_portrait(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        hero_card_id: &str,
        pal: Palette,
    ) {
        let clip = rect.intersect(ui.clip_rect());
        if !clip.is_positive() {
            return;
        }
        let p = ui.painter().with_clip_rect(clip);
        let dark_mode = ui.ctx().style().visuals.dark_mode;
        if let Some((tex, sz)) = self.hero_portrait_tex(hero_card_id) {
            let sw = sz.x.max(1.0);
            let sh = sz.y.max(1.0);
            let scale = (rect.width() / sw).min(rect.height() / sh);
            let fit_size = Vec2::new(sw * scale, sh * scale);
            let fit_rect = Rect::from_center_size(rect.center(), fit_size);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            p.image(tex, fit_rect, uv, Color32::WHITE);
        } else {
            let arch_r = ((rect.width() * 0.45).round().clamp(4.0, 24.0)) as u8;
            let rounding = CornerRadius {
                nw: arch_r,
                ne: arch_r,
                sw: 3,
                se: 3,
            };
            p.rect(
                rect,
                rounding,
                loading_silhouette(dark_mode),
                Stroke::new(1.0, pal.hairline),
                StrokeKind::Inside,
            );
        }
    }

    fn base_stats_for_minion(&self, card_id: &str, golden: bool) -> (Option<i32>, Option<i32>) {
        if card_id.is_empty() {
            return (None, None);
        }
        if !golden {
            return self
                .lookup_card(card_id)
                .map_or((None, None), |c| (c.attack, c.health));
        }
        if let Some(&idx) = self.card_index.get(card_id)
            && let Some(direct) = self.cards.get(idx)
            && (card_id.ends_with("_G") || direct.normal_dbf_id.is_some())
        {
            return (direct.attack, direct.health);
        }
        let normal = self.lookup_card(card_id);
        if let Some(card) = normal {
            if card.normal_dbf_id.is_some() {
                return (card.attack, card.health);
            }
            if let Some(gdbf) = card.golden_dbf_id
                && let Some(&gidx) = self.dbf_index.get(&gdbf)
                && let Some(gcard) = self.cards.get(gidx)
            {
                return (gcard.attack, gcard.health);
            }
        }
        let base = base_card_id(card_id);
        if !base.is_empty()
            && let Some(&gidx) = self.card_index.get(format!("{base}_G").as_str())
            && let Some(gcard) = self.cards.get(gidx)
        {
            return (gcard.attack, gcard.health);
        }
        normal.map_or((None, None), |c| {
            (
                c.attack.map(|a| a.saturating_mul(2)),
                c.health.map(|h| h.saturating_mul(2)),
            )
        })
    }

    pub fn current_lang(&self) -> Language {
        Language::from_u8(self.locale.load(Ordering::Relaxed))
    }

    pub fn set_language(&mut self, lang: Language) {
        self.locale.store(lang.to_u8(), Ordering::Relaxed);
        self.hover_cards.clear();
        self.unity_pending.clear();
        self.modifier_card_pending.clear();
        self.failed_ids.clear();
        self.network_failed_ids.clear();
        self.overlay.set_language(lang);
    }

    pub fn card_blizzard_url(&self, card_id: &str) -> Option<String> {
        if card_id.is_empty() {
            return None;
        }
        let direct = self.lookup_card(card_id);
        let dbf_id = direct
            .and_then(|c| c.normal_dbf_id.or(Some(c.dbf_id)))
            .or_else(|| self.lookup_card(base_card_id(card_id)).map(|c| c.dbf_id))
            .filter(|&id| id > 0)?;
        Some(blizzard_card_url(dbf_id, self.current_lang()))
    }

    pub fn card_render_url(&self, card_id: &str, golden: bool) -> String {
        let base = base_card_id(card_id);
        let cand = if golden && !base.is_empty() {
            self.golden_render_candidates(card_id)
                .into_iter()
                .next()
                .unwrap_or_else(|| format!("{base}_G_triple"))
        } else if !base.is_empty() {
            base.to_owned()
        } else {
            card_id.to_owned()
        };
        hsjson_card_image_url(&cand, self.current_lang())
    }

    pub fn card_name(&self, card_id: &str) -> String {
        let lang = self.current_lang();
        if card_id.is_empty() {
            return match lang {
                Language::En => "Unknown",
                Language::Ru => "Неизвестно",
            }
            .to_owned();
        }
        if super::models::is_placeholder_hero(card_id) {
            return super::models::placeholder_hero_label_for(lang).to_owned();
        }
        if let Some(card) = self.lookup_card(card_id)
            && !card.name.is_empty()
        {
            if super::models::is_placeholder_hero(&card.name) {
                return super::models::placeholder_hero_label_for(lang).to_owned();
            }
            return card.name.clone();
        }
        for cand in self.candidate_card_ids_with_catalog(card_id) {
            if let Some(entry) = self.token_entries.get(cand.as_str()) {
                if super::models::is_placeholder_hero(&entry.name) {
                    return super::models::placeholder_hero_label_for(lang).to_owned();
                }
                return entry.name.clone();
            }
        }
        card_id.to_owned()
    }

    pub fn paint_minion_token_in_rect_with_build(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        minion: &Minion,
        dim: bool,
        hs_build: Option<u32>,
    ) {
        self.paint_minion_token_core(ui, rect, minion, dim, None, hs_build);
    }

    pub fn paint_sim_minion_token_in_rect(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        minion: &Minion,
        dim: bool,
    ) {
        self.paint_minion_token_core(ui, rect, minion, dim, None, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_patch_minion_token(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        card_id: &str,
        tier: Option<u8>,
        atk: Option<i32>,
        hp: Option<i32>,
        stat_colors: Option<(Color32, Color32)>,
    ) {
        let minion = Minion {
            entity_id: 0,
            card_id: Some(card_id.to_owned()),
            position: 0,
            attack: atk,
            health: hp,
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: tier,
            enchantments: Vec::new(),
        };
        self.paint_minion_token_core(ui, rect, &minion, false, stat_colors, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_patch_spell_token(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        card_id: &str,
        tier: Option<u8>,
        cost: Option<u8>,
        cost_color: Color32,
        pal: Palette,
    ) {
        self.mark_card_visible(card_id);
        let radius = rect.width().min(rect.height()) * 0.42;
        self.paint_circular_medallion(
            ui,
            rect.center(),
            radius,
            card_id,
            pal.gold_accent,
            2.0,
            pal,
        );
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let w = rect.width();
        if let Some(t @ 1..=7) = tier {
            let tier_w = w * 0.28;
            let tier_rect =
                Rect::from_min_size(rect.min, Vec2::new(tier_w, tier_w * (134.0 / 129.0)));
            if let Some(tex) = self.layer(TIERS[usize::from(t - 1)]) {
                ui.painter().image(tex, tier_rect, uv, Color32::WHITE);
            } else {
                keyword_pip(
                    ui.painter(),
                    tier_rect.center(),
                    &t.to_string(),
                    w * 0.85,
                    Color32::from_rgb(217, 167, 74),
                );
            }
        }
        if let Some(c) = cost {
            self.paint_bg_coin_badge_colored(
                ui.painter(),
                Pos2::new(rect.right() - w * 0.14, rect.top() + rect.height() * 0.18),
                w * 0.34,
                c,
                cost_color,
            );
        }
    }

    pub fn paint_minion_portrait_thumb(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        minion: &Minion,
        pal: Palette,
    ) {
        let id = minion.card_id.as_deref().unwrap_or("");
        self.mark_visible_key(id);
        let name = self.card_name(id);
        let portrait_tex = self.portrait_art(id, &name);
        let dark_mode = ui.ctx().style().visuals.dark_mode;
        let port_key = canonical_art_key(id);
        let permanently_failed = !port_key.is_empty() && self.failed_ids.contains(&port_key);
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, pal.surface);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        if let Some(tex) = portrait_tex {
            p.image(tex, rect.shrink(1.0), uv, Color32::WHITE);
        } else if permanently_failed {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                initials(&name),
                mono(10.0),
                pal.text_secondary,
            );
        } else {
            p.rect_filled(
                rect.shrink(1.0),
                CornerRadius::ZERO,
                loading_silhouette(dark_mode),
            );
        }
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, pal.hairline),
            StrokeKind::Inside,
        );
    }

    fn paint_minion_token_core(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        minion: &Minion,
        dim: bool,
        stat_colors: Option<(Color32, Color32)>,
        hs_build: Option<u32>,
    ) {
        let width = rect.width();
        let has = |keyword: &str| minion.keywords.iter().any(|k| k == keyword);
        let id = minion.card_id.as_deref().unwrap_or("");
        self.mark_visible_key(id);
        let base = base_card_id(id);
        let card = self.lookup_card(id);
        let name = self.card_name(id);
        let hist = hs_build.and_then(|b| historical_card_for_build(id, b));
        let tier = minion
            .tavern_tier
            .or_else(|| hist.and_then(|h| h.tier))
            .or_else(|| card.and_then(|c| c.tier))
            .or_else(|| {
                self.token_entries
                    .get(id)
                    .or_else(|| self.token_entries.get(base))
                    .and_then(|e| e.tier)
            });
        let golden = minion.golden == Some(true) || id.ends_with("_G");

        let portrait_tex = self.portrait_art(id, &name);
        let dark_mode = ui.ctx().style().visuals.dark_mode;
        let port_key = canonical_art_key(id);
        let permanently_failed = !port_key.is_empty() && self.failed_ids.contains(&port_key);
        let painter = ui.painter();
        let tint = if dim {
            Color32::from_rgba_unmultiplied(255, 255, 255, 115)
        } else {
            Color32::WHITE
        };
        let point = |x: f32, y: f32| rect.min + Vec2::new(rect.width() * x, rect.height() * y);
        let (framed, center, radius) = Self::token_oval_geometry(rect);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

        if !dark_mode {
            painter.add(Shape::ellipse_stroke(
                center,
                radius + Vec2::splat(width * 0.05),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x16, 0x15, 0x13, 31)),
            ));
        }

        if has("TAUNT") {
            let layer = if golden {
                UiLayer::TauntGolden
            } else {
                UiLayer::Taunt
            };
            if let Some(tex) = self.layer(layer) {
                painter.image(tex, framed, uv, tint);
            } else {
                painter.rect_stroke(
                    relative(rect, 0.14, 0.08, 0.73, 0.81),
                    width * 0.16,
                    Stroke::new(2.0, Color32::from_rgb(142, 130, 112)),
                    StrokeKind::Outside,
                );
            }
        }

        let oval_rect = Rect::from_center_size(center, radius * 2.02);
        if let Some(tex) = portrait_tex {
            painter.image(tex, oval_rect, uv, tint);
        } else if permanently_failed {
            painter.add(Shape::ellipse_filled(
                center,
                radius,
                Color32::from_rgb(47, 40, 34),
            ));
            painter.text(
                center,
                Align2::CENTER_CENTER,
                initials(&name),
                hs_title((width * 0.23).max(8.0)),
                Color32::from_rgb(224, 195, 145),
            );
        } else {
            painter.add(Shape::ellipse_filled(
                center,
                radius,
                loading_silhouette(dark_mode),
            ));
        }

        let border_layer = if golden {
            UiLayer::BorderGolden
        } else {
            UiLayer::BorderNormal
        };
        if let Some(tex) = self.layer(border_layer) {
            painter.image(tex, framed, uv, tint);
        } else {
            painter.add(Shape::ellipse_stroke(
                center,
                radius,
                Stroke::new(
                    (width * 0.045).max(1.2),
                    if golden {
                        Color32::from_rgb(224, 174, 73)
                    } else {
                        Color32::from_rgb(185, 166, 141)
                    },
                ),
            ));
        }

        if has("REBORN") {
            let layer = if golden {
                UiLayer::RebornGolden
            } else {
                UiLayer::Reborn
            };
            if let Some(tex) = self.layer(layer) {
                painter.image(tex, framed, uv, tint);
            } else {
                painter.add(Shape::ellipse_stroke(
                    center,
                    radius + Vec2::splat(1.0),
                    Stroke::new(1.2, Color32::from_rgb(120, 210, 255)),
                ));
            }
        }

        if has("DIVINE_SHIELD") {
            if let Some(tex) = self.layer(UiLayer::Shield) {
                painter.image(tex, framed, uv, tint);
            } else {
                painter.add(Shape::ellipse_stroke(
                    center,
                    radius + Vec2::splat(3.0),
                    Stroke::new(1.5, Color32::from_rgb(255, 224, 102)),
                ));
            }
        }

        if has("STEALTH") {
            painter.add(Shape::ellipse_stroke(
                center,
                radius - Vec2::splat(1.5),
                Stroke::new(1.2, Color32::from_rgba_unmultiplied(180, 170, 220, 170)),
            ));
        }

        if has("RESILIENT") {
            crate::hdt_overlay::assets::paint_resilient_badge(painter, rect);
        }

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
        if has("BACON_RALLY") || has("RALLY") {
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
                    let bounds = fit_contain(
                        Rect::from_center_size(
                            point(cx, 0.845),
                            Vec2::new(rect.width() * 0.16, rect.height() * 0.175),
                        ),
                        48.0 / 67.0,
                    );
                    if let Some(tex) = self.layer(UiLayer::TokenPoisonous) {
                        painter.image(tex, bounds, uv, tint);
                    } else {
                        keyword_pip(
                            painter,
                            bounds.center(),
                            "P",
                            width,
                            Color32::from_rgb(106, 200, 106),
                        );
                    }
                }
                BottomBadge::Venomous => {
                    let bounds = fit_contain(
                        Rect::from_center_size(
                            point(cx, 0.855),
                            Vec2::new(rect.width() * 0.135, rect.height() * 0.155),
                        ),
                        0.65,
                    );
                    if let Some(tex) = self.layer(UiLayer::Venomous) {
                        painter.image(tex, bounds, uv, tint);
                    } else {
                        keyword_pip(
                            painter,
                            bounds.center(),
                            "V",
                            width,
                            Color32::from_rgb(185, 118, 225),
                        );
                    }
                }
                BottomBadge::Deathrattle => {
                    let bounds = fit_contain(
                        Rect::from_center_size(
                            point(cx, 0.855),
                            Vec2::new(rect.width() * 0.215, rect.height() * 0.145),
                        ),
                        1.35,
                    );
                    if let Some(tex) = self.layer(UiLayer::Deathrattle) {
                        painter.image(tex, bounds, uv, tint);
                    } else {
                        keyword_pip(
                            painter,
                            bounds.center(),
                            "DR",
                            width,
                            Color32::from_rgb(198, 198, 198),
                        );
                    }
                }
                BottomBadge::Rally => {
                    let bounds = fit_contain(
                        Rect::from_center_size(
                            point(cx, 0.852),
                            Vec2::new(rect.width() * 0.25, rect.height() * 0.145),
                        ),
                        75.0 / 47.0,
                    );
                    if let Some(tex) = self.layer(UiLayer::TokenRally) {
                        painter.image(tex, bounds, uv, tint);
                    } else {
                        keyword_pip(
                            painter,
                            bounds.center(),
                            "R",
                            width,
                            Color32::from_rgb(225, 178, 92),
                        );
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

        if let Some(t @ 1..=7) = tier {
            let tier_box = relative(rect, 0.357, -0.02, 0.286, 0.25);
            let tier_rect = fit_contain(tier_box, 129.0 / 134.0);
            if let Some(tex) = self.layer(TIERS[usize::from(t - 1)]) {
                painter.image(tex, tier_rect, uv, tint);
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

        if minion.attack != Some(0) || minion.health != Some(0) {
            let atk = format_stat(minion.attack, width);
            let hp = format_stat(minion.health, width);
            let (mut base_atk, mut base_hp) = self.base_stats_for_minion(id, golden);
            if let Some(h) = hist {
                let scale = if golden { 2 } else { 1 };
                if let Some(ha) = h.atk {
                    base_atk = Some(ha.saturating_mul(scale));
                }
                if let Some(hh) = h.hp {
                    base_hp = Some(hh.saturating_mul(scale));
                }
            }
            let stat_fg = |val: Option<i32>, base_val: Option<i32>| -> Color32 {
                let buffed = val.zip(base_val).is_some_and(|(v, b)| v > b);
                let (r, g, b) = if buffed {
                    (92, 255, 92)
                } else {
                    (248, 248, 248)
                };
                if dim {
                    Color32::from_rgba_unmultiplied(r, g, b, 165)
                } else {
                    Color32::from_rgb(r, g, b)
                }
            };
            let max_len = atk.len().max(hp.len());
            let mut font_size = width
                * match max_len {
                    0..=2 => 0.225,
                    3 => 0.175,
                    4 => 0.138,
                    _ => 0.120,
                };
            let (atk_x, hp_x) = if max_len >= 3 {
                (0.26, 0.75)
            } else {
                (0.31, 0.72)
            };
            let stroke_r = (width / 50.0).clamp(0.9, 2.2);
            font_size = fit_token_stat_font_size(
                painter,
                &atk,
                &hp,
                width,
                (atk_x, hp_x),
                stroke_r,
                font_size,
            );
            let atk_fg = match stat_colors {
                Some((a, _)) => a,
                None => stat_fg(minion.attack, base_atk),
            };
            let hp_fg = match stat_colors {
                Some((_, h)) => h,
                None => stat_fg(minion.health, base_hp),
            };
            outlined_hs_text(
                painter,
                point(atk_x, 0.69),
                &atk,
                hs_title(font_size),
                atk_fg,
                stroke_r,
            );
            outlined_hs_text(
                painter,
                point(hp_x, 0.69),
                &hp,
                hs_title(font_size),
                hp_fg,
                stroke_r,
            );
        }

        if hist.is_some() && width >= 28.0 {
            let dot_pos = Pos2::new(center.x + radius.x * 0.78, center.y - radius.y * 0.78);
            painter.circle_filled(dot_pos, 3.6, Color32::BLACK);
            painter.circle_filled(dot_pos, 2.4, ACCENT_CORAL);
        }
    }

    fn token_oval_geometry(rect: Rect) -> (Rect, Pos2, Vec2) {
        let framed = Rect::from_min_max(
            rect.min,
            rect.min + Vec2::new(rect.width() * 1.0286, rect.height()),
        );
        let center = Pos2::new(
            framed.left() + framed.width() * 0.5015,
            framed.top() + framed.height() * 0.4660,
        );
        let radius = Vec2::new(framed.width() * 0.299, framed.height() * 0.346);
        (framed, center, radius)
    }

    pub fn paint_token_selection_ring(painter: &egui::Painter, rect: Rect, dark_mode: bool) {
        let (framed, center, _) = Self::token_oval_geometry(rect);
        let radius = Vec2::new(framed.width() * 0.335, framed.height() * 0.382);
        let (ring_color, glow_color) = if dark_mode {
            (
                Color32::from_rgb(0xE2, 0xB7, 0x4B),
                Color32::from_rgba_unmultiplied(0xE2, 0xB7, 0x4B, 68),
            )
        } else {
            (
                Color32::from_rgb(0x1A, 0x1A, 0x1A),
                Color32::from_rgba_unmultiplied(0x1A, 0x1A, 0x1A, 46),
            )
        };
        painter.add(Shape::ellipse_stroke(
            center,
            radius + Vec2::splat(1.5),
            Stroke::new(4.5, glow_color),
        ));
        painter.add(Shape::ellipse_stroke(
            center,
            radius,
            Stroke::new(2.0, ring_color),
        ));
    }

    #[allow(dead_code)]
    pub fn paint_token_highlight_ring(painter: &egui::Painter, rect: Rect, color: Color32) {
        let (framed, center, _) = Self::token_oval_geometry(rect);
        let radius = Vec2::new(framed.width() * 0.330, framed.height() * 0.378);
        painter.add(Shape::ellipse_stroke(
            center,
            radius,
            Stroke::new(2.5, color),
        ));
    }

    pub fn paint_ghost_token_ring(painter: &egui::Painter, rect: Rect, dark_mode: bool) {
        let (framed, center, _) = Self::token_oval_geometry(rect);
        let radius = Vec2::new(framed.width() * 0.330, framed.height() * 0.378);
        let (ring_color, glow_color) = if dark_mode {
            (
                Color32::from_rgba_unmultiplied(120, 206, 255, 210),
                Color32::from_rgba_unmultiplied(120, 206, 255, 58),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(36, 114, 168, 210),
                Color32::from_rgba_unmultiplied(36, 114, 168, 42),
            )
        };
        painter.add(Shape::ellipse_stroke(
            center,
            radius + Vec2::splat(1.4),
            Stroke::new(3.5, glow_color),
        ));
        painter.add(Shape::ellipse_stroke(
            center,
            radius,
            Stroke::new(1.5, ring_color),
        ));
    }

    pub fn paint_etched_oval_socket(
        painter: &egui::Painter,
        rect: Rect,
        pal: Palette,
        show_plus: bool,
        highlight_stroke: Option<Color32>,
    ) {
        let center = rect.center();
        let radius = Vec2::new(
            rect.width() * 0.34,
            (rect.height() * 0.42).min(rect.width() * 0.435),
        );
        painter.add(Shape::ellipse_filled(center, radius, pal.socket_fill));
        painter.add(Shape::ellipse_stroke(
            center,
            radius,
            Stroke::new(1.0, highlight_stroke.unwrap_or(pal.socket_stroke)),
        ));
        if show_plus {
            painter.text(
                center,
                Align2::CENTER_CENTER,
                "+",
                mono((rect.width() * 0.22).clamp(12.0, 18.0)),
                highlight_stroke.unwrap_or(pal.text_muted),
            );
        }
    }

    fn paint_clipped_circle_art(
        &mut self,
        ui: &mut egui::Ui,
        center: Pos2,
        radius: f32,
        card_id: &str,
        pal: Palette,
    ) {
        let p = ui.painter();
        let tex = self
            .square_tile_tex(card_id)
            .or_else(|| self.overlay.square_tile(card_id));
        let label = self.card_name(card_id);
        let dark_mode = ui.ctx().style().visuals.dark_mode;
        let tile_key = canonical_art_key(card_id);
        self.mark_visible_key(&tile_key);
        let permanently_failed = !tile_key.is_empty() && self.failed_ids.contains(&tile_key);

        if let Some(tex) = tex {
            const SEGMENTS: usize = 32;
            let mut mesh = Mesh::with_texture(tex);
            mesh.colored_vertex(center, Color32::WHITE);
            mesh.vertices[0].uv = Pos2::new(0.5, 0.5);
            for i in 0..=SEGMENTS {
                let angle = (i as f32 / SEGMENTS as f32) * std::f32::consts::TAU;
                let (sin_a, cos_a) = angle.sin_cos();
                let pos = Pos2::new(center.x + radius * cos_a, center.y + radius * sin_a);
                let uv = Pos2::new(0.5 + 0.48 * cos_a, 0.5 + 0.48 * sin_a);
                let idx = mesh.vertices.len() as u32;
                mesh.colored_vertex(pos, Color32::WHITE);
                mesh.vertices[idx as usize].uv = uv;
                if i > 0 {
                    mesh.add_triangle(0, idx - 1, idx);
                }
            }
            p.add(Shape::mesh(mesh));
        } else if permanently_failed {
            p.text(
                center,
                Align2::CENTER_CENTER,
                initials(&label),
                mono((radius * 0.6).clamp(8.5, 12.0)),
                pal.text_secondary,
            );
        } else {
            p.circle_filled(
                center,
                (radius - 1.5).max(1.0),
                loading_silhouette(dark_mode),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_circular_medallion(
        &mut self,
        ui: &mut egui::Ui,
        center: Pos2,
        radius: f32,
        card_id: &str,
        ring_color: Color32,
        ring_width: f32,
        pal: Palette,
    ) {
        ui.painter().circle_filled(center, radius, pal.tonal_fill);
        let r_in = (radius - ring_width * 0.5).max(1.0);
        self.paint_clipped_circle_art(ui, center, r_in, card_id, pal);
        ui.painter()
            .circle_stroke(center, radius, Stroke::new(ring_width, ring_color));
    }

    pub fn modifier_coin_cost(&self, card_id: &str) -> Option<u8> {
        modifier_coin_cost_for_card(self.lookup_card(card_id), card_id)
    }

    pub fn hero_power_coin_cost(&self, card_id: &str) -> Option<u8> {
        let card = self.lookup_card(card_id)?;
        let raw_text = self.card_texts.get(card.id.as_str()).map(String::as_str);
        hero_power_coin_cost_for_card(Some(card), raw_text)
    }

    pub fn mark_card_visible(&mut self, card_id: &str) {
        self.mark_visible_key(&canonical_art_key(card_id));
    }

    fn paint_bg_coin_badge(&self, painter: &egui::Painter, center: Pos2, diameter: f32, cost: u8) {
        self.paint_bg_coin_badge_colored(painter, center, diameter, cost, Color32::WHITE);
    }

    fn paint_bg_coin_badge_colored(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        diameter: f32,
        cost: u8,
        num_color: Color32,
    ) {
        let coin_rect = Rect::from_center_size(center, Vec2::splat(diameter));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        if let Some(tex) = self.layer(UiLayer::BgCoin) {
            painter.image(tex, coin_rect, uv, Color32::WHITE);
        } else {
            let r = diameter * 0.45;
            painter.circle_filled(center, r, Color32::from_rgb(0xE3, 0xB0, 0x34));
            painter.circle_stroke(
                center,
                r,
                Stroke::new(
                    (diameter * 0.08).max(1.0),
                    Color32::from_rgb(0x2E, 0x1A, 0x06),
                ),
            );
            painter.circle_stroke(
                center,
                (r * 0.76).max(1.0),
                Stroke::new(
                    (diameter * 0.06).max(0.8),
                    Color32::from_rgb(0xF7, 0xD7, 0x6B),
                ),
            );
        }
        if diameter >= 9.0 {
            outlined_hs_text(
                painter,
                Pos2::new(center.x, center.y + diameter * 0.02),
                &cost.to_string(),
                hs_title((diameter * 0.68).clamp(8.5, 18.0)),
                num_color,
                (diameter / 14.0).clamp(0.9, 1.8),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_trinket_token(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        card_id: &str,
        frame_tint: Color32,
        hover_ring: Option<Color32>,
        pal: Palette,
    ) {
        self.paint_trinket_token_with_cost(
            ui,
            rect,
            card_id,
            frame_tint,
            hover_ring,
            None,
            Color32::WHITE,
            pal,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_trinket_token_with_cost(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        card_id: &str,
        frame_tint: Color32,
        hover_ring: Option<Color32>,
        cost_override: Option<Option<u8>>,
        coin_num_color: Color32,
        pal: Palette,
    ) {
        self.mark_card_visible(card_id);
        if let Some(frame_tex) = self.layer(UiLayer::TrinketFrame) {
            let art_center = Pos2::new(rect.center().x, rect.top() + rect.height() * 0.54);
            let art_r = rect.width() * 0.34;
            ui.painter()
                .circle_filled(art_center, art_r, pal.tonal_fill);
            self.paint_clipped_circle_art(ui, art_center, art_r, card_id, pal);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            ui.painter().image(frame_tex, rect, uv, frame_tint);
            if let Some(hl) = hover_ring {
                ui.painter()
                    .circle_stroke(art_center, rect.width() * 0.39, Stroke::new(2.0, hl));
            }
        } else {
            self.paint_circular_medallion(
                ui,
                rect.center(),
                rect.width() * 0.44,
                card_id,
                hover_ring.unwrap_or(frame_tint),
                2.0,
                pal,
            );
        }
        let cost = cost_override.unwrap_or_else(|| self.modifier_coin_cost(card_id));
        if rect.width() >= 22.0
            && let Some(cost) = cost
        {
            self.paint_bg_coin_badge_colored(
                ui.painter(),
                Pos2::new(rect.center().x, rect.top() + rect.height() * 0.19),
                rect.width() * 0.38,
                cost,
                coin_num_color,
            );
        }
    }

    pub fn paint_timewarp_token(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        card_id: &str,
        tier: bg_state_engine::TimewarpTier,
        hover_ring: Option<Color32>,
        pal: Palette,
    ) {
        self.mark_card_visible(card_id);
        let is_light = pal.bg.r() > 128;
        let (frame_tint, accent_ring) = match tier {
            bg_state_engine::TimewarpTier::Minor => (
                Color32::from_rgb(175, 228, 255),
                if is_light {
                    Color32::from_rgb(14, 122, 168)
                } else {
                    Color32::from_rgb(90, 200, 250)
                },
            ),
            bg_state_engine::TimewarpTier::Major => (
                Color32::from_rgb(255, 228, 165),
                if is_light {
                    Color32::from_rgb(168, 108, 0)
                } else {
                    Color32::from_rgb(245, 183, 59)
                },
            ),
        };
        if let Some(frame_tex) = self.layer(UiLayer::TrinketFrame) {
            let art_center = Pos2::new(rect.center().x, rect.top() + rect.height() * 0.54);
            let art_r = rect.width() * 0.34;
            ui.painter()
                .circle_filled(art_center, art_r, pal.tonal_fill);
            self.paint_clipped_circle_art(ui, art_center, art_r, card_id, pal);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            ui.painter().image(frame_tex, rect, uv, frame_tint);
            ui.painter().circle_stroke(
                art_center,
                rect.width() * 0.39,
                Stroke::new(
                    if hover_ring.is_some() { 2.0 } else { 1.5 },
                    hover_ring.unwrap_or(accent_ring),
                ),
            );
        } else {
            self.paint_circular_medallion(
                ui,
                rect.center(),
                rect.width() * 0.44,
                card_id,
                hover_ring.unwrap_or(accent_ring),
                if hover_ring.is_some() { 2.0 } else { 1.5 },
                pal,
            );
        }
    }

    pub fn paint_hero_power_token(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        card_id: Option<&str>,
        active_or_hovered: bool,
        pal: Palette,
    ) {
        let art_center = Pos2::new(rect.center().x, rect.top() + rect.height() * 0.55);
        let art_r = rect.width() * 0.34;
        if let Some(frame_tex) = self.layer(UiLayer::HeroPowerFrame) {
            ui.painter()
                .circle_filled(art_center, art_r, pal.tonal_fill);
            if let Some(cid) = card_id {
                self.paint_clipped_circle_art(ui, art_center, art_r, cid, pal);
            }
            let frame_tint = if active_or_hovered {
                Color32::from_rgb(255, 224, 185)
            } else if card_id.is_none() {
                Color32::from_rgba_unmultiplied(215, 215, 220, 195)
            } else {
                Color32::WHITE
            };
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            ui.painter().image(frame_tex, rect, uv, frame_tint);
            if card_id.is_none() {
                ui.painter().text(
                    art_center,
                    Align2::CENTER_CENTER,
                    "HP",
                    mono((rect.width() * 0.21).clamp(9.5, 14.0)),
                    pal.text_secondary,
                );
            }
            if active_or_hovered {
                ui.painter().circle_stroke(
                    art_center,
                    rect.width() * 0.41,
                    Stroke::new(2.0, pal.accent_coral),
                );
            }
        } else if let Some(cid) = card_id {
            self.paint_circular_medallion(
                ui,
                rect.center(),
                rect.width() * 0.44,
                cid,
                if active_or_hovered {
                    pal.accent_coral
                } else {
                    Color32::from_rgb(0xE2, 0xB7, 0x4B)
                },
                2.0,
                pal,
            );
        } else {
            ui.painter().circle(
                rect.center(),
                rect.width() * 0.43,
                if active_or_hovered {
                    pal.tonal_hover
                } else {
                    pal.tonal_fill
                },
                Stroke::new(
                    2.0,
                    if active_or_hovered {
                        pal.accent_coral
                    } else {
                        Color32::from_rgb(0xE2, 0xB7, 0x4B).gamma_multiply(0.75)
                    },
                ),
            );
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "HP",
                mono((rect.width() * 0.22).clamp(9.5, 14.0)),
                pal.text_secondary,
            );
        }
        if rect.width() >= 22.0
            && let Some(cid) = card_id
            && let Some(cost) = self.hero_power_coin_cost(cid)
        {
            self.paint_bg_coin_badge(
                ui.painter(),
                Pos2::new(rect.center().x, rect.top() + rect.height() * 0.18),
                rect.width() * 0.38,
                cost,
            );
        }
    }

    pub fn paint_hero_tier_token(
        &self,
        ui: &mut egui::Ui,
        rect: Rect,
        tier: u8,
        hovered: bool,
        pal: Palette,
    ) {
        self.paint_hero_tier_token_on_painter(ui.painter(), rect, tier, hovered, pal);
    }

    pub fn paint_hero_tier_token_on_painter(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        tier: u8,
        hovered: bool,
        pal: Palette,
    ) {
        let t = tier.clamp(1, 7);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        if let Some(tex) = self.layer(TIERS[usize::from(t - 1)]) {
            let tint = if hovered {
                Color32::from_rgb(255, 240, 200)
            } else {
                Color32::WHITE
            };
            painter.image(tex, rect, uv, tint);
        } else {
            painter.circle(
                rect.center(),
                rect.width() * 0.45,
                pal.dock_bg,
                Stroke::new(1.2, Color32::from_rgb(0xE2, 0xB7, 0x4B)),
            );
            outlined_hs_text(
                painter,
                rect.center(),
                &format!("T{t}"),
                hs_title((rect.width() * 0.42).clamp(10.0, 16.0)),
                Color32::WHITE,
                1.1,
            );
        }
    }

    pub fn paint_hero_armor_token(&self, ui: &mut egui::Ui, rect: Rect, armor: u16, hovered: bool) {
        let alpha = if armor == 0 && !hovered {
            65_u8
        } else if armor == 0 {
            175_u8
        } else {
            255_u8
        };
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        if let Some(tex) = self.layer(UiLayer::HeroArmor) {
            ui.painter().image(
                tex,
                rect,
                uv,
                Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
            );
        } else {
            ui.painter().circle(
                rect.center(),
                rect.width() * 0.42,
                Color32::from_rgba_unmultiplied(0x2A, 0x33, 0x3F, alpha),
                Stroke::new(
                    1.2,
                    Color32::from_rgba_unmultiplied(0x88, 0x9C, 0xB4, alpha),
                ),
            );
        }
        if armor > 0 || hovered {
            let label = armor.to_string();
            let font_sz = rect.width()
                * match label.len() {
                    0..=2 => 0.44,
                    3 => 0.35,
                    _ => 0.30,
                };
            outlined_hs_text(
                ui.painter(),
                Pos2::new(rect.center().x, rect.center().y - rect.height() * 0.04),
                &label,
                hs_title(font_sz.clamp(10.0, 18.0)),
                Color32::WHITE,
                (rect.width() / 26.0).clamp(1.0, 1.6),
            );
        }
    }

    pub fn paint_hero_health_token(&self, ui: &mut egui::Ui, rect: Rect, hp: u16) {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        if let Some(tex) = self.layer(UiLayer::HeroHealth) {
            ui.painter().image(tex, rect, uv, Color32::WHITE);
        } else {
            ui.painter().circle(
                Pos2::new(rect.center().x, rect.top() + rect.height() * 0.56),
                rect.width() * 0.40,
                Color32::from_rgb(0x9E, 0x1B, 0x1B),
                Stroke::new(1.2, Color32::from_rgb(0xD9, 0x53, 0x53)),
            );
        }
        let label = hp.to_string();
        let font_sz = rect.width()
            * match label.len() {
                0..=2 => 0.44,
                3 => 0.35,
                _ => 0.30,
            };
        outlined_hs_text(
            ui.painter(),
            Pos2::new(rect.center().x, rect.top() + rect.height() * 0.60),
            &label,
            hs_title(font_sz.clamp(10.0, 19.0)),
            Color32::WHITE,
            (rect.width() / 26.0).clamp(1.0, 1.7),
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_square_tile(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        card_id: &str,
        chosen: bool,
        border: egui::Color32,
        cost: Option<u8>,
        pal: Palette,
    ) {
        self.paint_square_tile_with_unit(
            ui,
            rect,
            card_id,
            chosen,
            border,
            cost.map(|c| (c, "g")),
            pal,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_square_tile_with_unit(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        card_id: &str,
        chosen: bool,
        border: Color32,
        cost_badge: Option<(u8, &str)>,
        pal: Palette,
    ) {
        let tex = self
            .square_tile_tex(card_id)
            .or_else(|| self.overlay.square_tile(card_id));
        let label = self.card_name(card_id);
        let dark_mode = ui.ctx().style().visuals.dark_mode;
        let tile_key = canonical_art_key(card_id);
        self.mark_visible_key(&tile_key);
        let permanently_failed = !tile_key.is_empty() && self.failed_ids.contains(&tile_key);
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::ZERO, pal.bg);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let tint = if chosen {
            Color32::WHITE
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 90)
        };
        if let Some(tex) = tex {
            p.image(tex, rect.shrink(1.0), uv, tint);
        } else if permanently_failed {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                initials(&label),
                mono(9.0),
                if chosen {
                    pal.text_secondary
                } else {
                    pal.text_muted
                },
            );
        } else {
            p.rect_filled(
                rect.shrink(1.0),
                CornerRadius::ZERO,
                loading_silhouette(dark_mode),
            );
        }
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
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
            let bg_alpha = if chosen { 230 } else { 150 };
            let fg = if chosen {
                Color32::WHITE
            } else {
                Color32::from_rgba_unmultiplied(210, 210, 210, 140)
            };
            p.rect_filled(
                badge_rect,
                CornerRadius::ZERO,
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

    pub fn show_card_preview_tooltip_with_build(
        &mut self,
        ctx: &egui::Context,
        anchor: egui::Rect,
        minion: &Minion,
        hs_build: Option<u32>,
    ) {
        self.show_card_preview_tooltip_with_note(ctx, anchor, minion, hs_build, None);
    }

    pub fn show_card_preview_tooltip_with_note(
        &mut self,
        ctx: &egui::Context,
        anchor: egui::Rect,
        minion: &Minion,
        hs_build: Option<u32>,
        note: Option<&str>,
    ) {
        let id = minion.card_id.as_deref().unwrap_or("");
        self.mark_visible_key(id);
        if let Some(build) = hs_build
            && let Some(hist) = historical_card_for_build(id, build)
        {
            self.show_historical_card_tooltip(ctx, anchor, id, hist, Some(minion));
            return;
        }
        let base = base_card_id(id).to_owned();
        let golden = minion.golden == Some(true)
            || id.ends_with("_G")
            || self
                .lookup_card(id)
                .is_some_and(|c| c.id == id && c.normal_dbf_id.is_some());
        let unity_key = Self::unity_art_key(id, golden);
        self.mark_visible_key(&unity_key);
        let unity_tex = self.unity_card(id, golden);
        if unity_tex.is_none()
            && !unity_key.is_empty()
            && self.unity_pending.contains(&unity_key)
            && !self.failed_ids.contains(&unity_key)
        {
            return;
        }

        let (mut bleed_l, mut bleed_r, mut bleed_t, mut bleed_b, mut card_w, mut card_h) =
            if let Some((_, sz)) = unity_tex {
                let cw = 264.0_f32;
                let ch = if sz.x > 1.0 {
                    (cw * (sz.y / sz.x)).clamp(cw * 1.25, cw * 1.55)
                } else {
                    cw * (400.0 / 282.0)
                };
                (8.0_f32, 12.0_f32, 0.0_f32, 6.0_f32, cw, ch)
            } else {
                let cw = GOLDEN_CARD_W;
                let ch = if golden {
                    cw * GOLDEN_CARD_ASPECT
                } else {
                    cw * (632.0 / 420.0)
                };
                (cw * 0.11, cw * 0.14, ch * 0.05, ch * 0.06, cw, ch)
            };
        let mut total_w = card_w + bleed_l + bleed_r;
        let mut base_h = card_h + bleed_t + bleed_b;
        let build_note = hs_build.filter(|&b| b > 0 && b < 236_000);
        let note_text = note.map(str::trim).filter(|n| !n.is_empty());
        let rev_h = if build_note.is_some() { 26.0 } else { 0.0 };
        let note_h = if note_text.is_some() { 26.0 } else { 0.0 };
        let extra_h = (if rev_h > 0.0 { rev_h + 4.0 } else { 0.0 })
            + (if note_h > 0.0 { note_h + 4.0 } else { 0.0 });
        let mut total_h = base_h + extra_h;

        let bounds = ctx.content_rect().shrink(8.0);
        if total_h > bounds.height() && bounds.height() > extra_h + 40.0 {
            let scale = ((bounds.height() - extra_h) / base_h.max(1.0)).clamp(0.45, 1.0);
            card_w *= scale;
            card_h *= scale;
            bleed_l *= scale;
            bleed_r *= scale;
            bleed_t *= scale;
            bleed_b *= scale;
            total_w = card_w + bleed_l + bleed_r;
            base_h = card_h + bleed_t + bleed_b;
            total_h = base_h + extra_h;
        }

        let (x, y) = clamp_tooltip_pos(ctx, anchor, total_w, total_h);
        let (name, tier, tribe_label, rules_text, art_tex) = if unity_tex.is_some() {
            (String::new(), None, None, String::new(), None)
        } else {
            let name = self.card_name(id);
            let (tier, tribe_label, rules_text) = self.describe_card(id, minion);
            let art_tex = self.portrait_art(id, &name);
            (name, tier, tribe_label, rules_text, art_tex)
        };

        egui::Area::new(Id::new("cinder_card_preview_tooltip"))
            .order(Order::Tooltip)
            .interactable(false)
            .fixed_pos(Pos2::new(x, y))
            .constrain_to(bounds)
            .show(ctx, |ui| {
                let (outer, _) =
                    ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());
                let card_rect = Rect::from_min_size(
                    Pos2::new(outer.left() + bleed_l, outer.top() + bleed_t),
                    Vec2::new(card_w, card_h),
                );
                if let Some((tex, _)) = unity_tex {
                    self.paint_unity_card_with_live_stats(
                        ui.painter(),
                        card_rect,
                        tex,
                        minion,
                        golden,
                    );
                } else {
                    self.paint_composited_card(
                        ui.painter(),
                        card_rect,
                        minion,
                        &base,
                        &name,
                        tier,
                        tribe_label.as_deref(),
                        &rules_text,
                        golden,
                        art_tex,
                    );
                }
                let mut footer_y = outer.top() + base_h + 4.0;
                if let Some(build) = build_note {
                    let footer = Rect::from_min_size(
                        Pos2::new(outer.left(), footer_y),
                        Vec2::new(total_w, rev_h),
                    );
                    paint_build_strip(ui.painter(), footer, build);
                    footer_y += rev_h + 4.0;
                }
                if let Some(note_str) = note_text {
                    let footer = Rect::from_min_size(
                        Pos2::new(outer.left(), footer_y),
                        Vec2::new(total_w, note_h),
                    );
                    paint_note_strip(
                        ui.painter(),
                        footer,
                        note_str,
                        Color32::from_rgb(0x78, 0xCE, 0xFF),
                    );
                }
            });
    }

    pub fn show_tile_card_preview(
        &mut self,
        ctx: &egui::Context,
        anchor: egui::Rect,
        card_id: &str,
        hs_build: Option<u32>,
    ) {
        if let Some(build) = hs_build
            && let Some(hist) = historical_card_for_build(card_id, build)
        {
            self.show_historical_card_tooltip(ctx, anchor, card_id, hist, None);
            return;
        }
        let card_tex = self.modifier_card(card_id);
        let art_key = canonical_art_key(card_id);
        self.mark_visible_key(&art_key);
        if card_tex.is_none()
            && self.modifier_card_pending.contains(&art_key)
            && !self.failed_ids.contains(&art_key)
        {
            return;
        }
        let tile_tex = self
            .square_tile_tex(card_id)
            .or_else(|| self.overlay.square_tile(card_id));

        let mut card_w = 248.0_f32;
        let mut card_h = match card_tex {
            Some((_, sz)) if sz.x > 1.0 => (card_w * (sz.y / sz.x)).clamp(220.0, 380.0),
            _ => 176.0,
        };
        let build_note = hs_build.filter(|&b| b > 0 && b < 236_000);
        let rev_h = if build_note.is_some() { 26.0 } else { 0.0 };
        let extra_h = if rev_h > 0.0 { rev_h + 4.0 } else { 0.0 };
        let mut total_w = card_w;
        let mut total_h = card_h + extra_h;

        let bounds = ctx.content_rect().shrink(8.0);
        if total_h > bounds.height() && bounds.height() > extra_h + 40.0 {
            let scale = ((bounds.height() - extra_h) / card_h.max(1.0)).clamp(0.45, 1.0);
            card_w *= scale;
            card_h *= scale;
            total_w = card_w;
            total_h = card_h + extra_h;
        }

        let (x, y) = clamp_tooltip_pos(ctx, anchor, total_w, total_h);
        let pal = Palette::of(ctx);
        let title = self.card_name(card_id);
        let meta_line = self
            .lookup_card(card_id)
            .map(|c| {
                if !c.races.is_empty() {
                    let races = c
                        .races
                        .iter()
                        .map(|r| pretty_race(r))
                        .collect::<Vec<_>>()
                        .join(" / ");
                    format!("{} · {races}", c.kind)
                } else {
                    c.kind.clone()
                }
            })
            .unwrap_or_else(|| card_id.to_owned());
        let fallback_rules = self
            .lookup_rules_text(card_id, false)
            .unwrap_or_else(|| card_id.to_owned());

        egui::Area::new(Id::new("cinder_tile_card_preview"))
            .order(Order::Tooltip)
            .interactable(false)
            .fixed_pos(Pos2::new(x, y))
            .constrain_to(bounds)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 20,
                        spread: 2,
                        color: Color32::from_black_alpha(190),
                    })
                    .show(ui, |ui| {
                        let (outer, _) =
                            ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());
                        let p = ui.painter();
                        let card_rect = Rect::from_min_size(outer.min, Vec2::new(card_w, card_h));
                        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

                        if let Some((tex, _)) = card_tex {
                            p.image(tex, card_rect, uv, Color32::WHITE);
                        } else {
                            p.rect(
                                card_rect,
                                CornerRadius::ZERO,
                                pal.surface,
                                Stroke::new(1.0, pal.hairline),
                                StrokeKind::Inside,
                            );
                            if let Some(tex) = tile_tex {
                                let art_rect = Rect::from_min_size(
                                    Pos2::new(card_rect.left() + 14.0, card_rect.top() + 14.0),
                                    Vec2::new(56.0, 56.0),
                                );
                                p.image(tex, art_rect, uv, Color32::WHITE);
                                p.rect_stroke(
                                    art_rect,
                                    CornerRadius::ZERO,
                                    Stroke::new(1.0, pal.hairline),
                                    StrokeKind::Inside,
                                );
                            }
                            let text_x = if tile_tex.is_some() {
                                card_rect.left() + 82.0
                            } else {
                                card_rect.left() + 14.0
                            };
                            p.text(
                                Pos2::new(text_x, card_rect.top() + 26.0),
                                Align2::LEFT_CENTER,
                                &title,
                                sans(14.0),
                                pal.text_primary,
                            );
                            p.text(
                                Pos2::new(text_x, card_rect.top() + 46.0),
                                Align2::LEFT_CENTER,
                                meta_line,
                                mono(10.0),
                                pal.accent_coral,
                            );
                            let body_galley = p.layout(
                                fallback_rules.replace("<b>", "").replace("</b>", ""),
                                sans(11.5),
                                pal.text_secondary,
                                (card_rect.width() - 28.0).max(80.0),
                            );
                            p.galley(
                                Pos2::new(card_rect.left() + 14.0, card_rect.top() + 84.0),
                                body_galley,
                                pal.text_secondary,
                            );
                        }

                        if let Some(build) = build_note {
                            let footer = Rect::from_min_size(
                                Pos2::new(outer.left(), outer.top() + card_h + 4.0),
                                Vec2::new(total_w, rev_h),
                            );
                            paint_build_strip(p, footer, build);
                        }
                    });
            });
    }

    fn layer(&self, layer: UiLayer) -> Option<TextureId> {
        self.ui_layers.get(&layer).map(TextureHandle::id)
    }

    fn enqueue_portrait_art(&mut self, card_id: &str, name: &str, max_pending: usize) -> bool {
        if card_id.is_empty() {
            return false;
        }
        let key = canonical_art_key(card_id);
        if key.is_empty()
            || self.portraits.contains_key(&key)
            || self.portrait_pending.contains(&key)
            || self.portrait_pending.len() >= max_pending
        {
            return false;
        }
        let candidates = self.candidate_card_ids_with_catalog(card_id);
        if self
            .requests
            .try_send(DecodeReq::Portrait {
                key: key.clone(),
                candidates,
                name: name.to_owned(),
            })
            .is_ok()
        {
            self.portrait_pending.insert(key);
            return true;
        }
        false
    }

    fn portrait_art(&mut self, card_id: &str, name: &str) -> Option<TextureId> {
        if card_id.is_empty() {
            return None;
        }
        let key = canonical_art_key(card_id);
        self.clock += 1;
        let now = self.clock;
        if let Some(entry) = self.portraits.get_mut(&key) {
            entry.last_used = now;
            return entry.texture.as_ref().map(TextureHandle::id);
        }
        self.enqueue_portrait_art(card_id, name, MAX_PORTRAIT_PENDING);
        None
    }

    fn unity_card(&mut self, card_id: &str, golden: bool) -> Option<(TextureId, Vec2)> {
        if card_id.is_empty() {
            return None;
        }
        let art_key = Self::unity_art_key(card_id, golden);
        let cache_key = format!("bgs:{art_key}");
        self.clock += 1;
        let now = self.clock;
        if let Some(entry) = self.hover_cards.get_mut(&cache_key) {
            entry.last_used = now;
            return entry.texture.as_ref().map(|t| (t.id(), t.size_vec2()));
        }
        let candidates = if golden {
            self.golden_render_candidates(card_id)
        } else {
            self.candidate_card_ids_with_catalog(base_card_id(card_id))
        };
        if !self.unity_pending.contains(&art_key)
            && self.unity_pending.len() < 8
            && self
                .requests
                .try_send(DecodeReq::UnityCard {
                    key: art_key.clone(),
                    candidates,
                    allow_local: !golden && self.current_lang() == Language::En,
                })
                .is_ok()
        {
            self.unity_pending.insert(art_key);
        }
        None
    }

    fn modifier_card(&mut self, card_id: &str) -> Option<(TextureId, Vec2)> {
        if card_id.is_empty() {
            return None;
        }
        let art_key = canonical_art_key(card_id);
        let cache_key = format!("mod:{art_key}");
        self.clock += 1;
        let now = self.clock;
        if let Some(entry) = self.hover_cards.get_mut(&cache_key) {
            entry.last_used = now;
            return entry.texture.as_ref().map(|t| (t.id(), t.size_vec2()));
        }
        let candidates = self.candidate_card_ids_with_catalog(card_id);
        if !self.modifier_card_pending.contains(&art_key)
            && self.modifier_card_pending.len() < 8
            && self
                .requests
                .try_send(DecodeReq::ModifierCard {
                    key: art_key.clone(),
                    candidates,
                    allow_local: self.current_lang() == Language::En,
                })
                .is_ok()
        {
            self.modifier_card_pending.insert(art_key);
        }
        None
    }

    fn enqueue_square_tile(&mut self, card_id: &str, max_pending: usize) -> bool {
        if card_id.is_empty() {
            return false;
        }
        let art_key = canonical_art_key(card_id);
        if art_key.is_empty()
            || self.square_tiles.contains_key(&art_key)
            || self.tile_pending.contains(&art_key)
            || self.tile_pending.len() >= max_pending
        {
            return false;
        }
        let candidates = self.candidate_card_ids_with_catalog(card_id);
        if self
            .requests
            .try_send(DecodeReq::SquareTile {
                key: art_key.clone(),
                candidates,
            })
            .is_ok()
        {
            self.tile_pending.insert(art_key);
            return true;
        }
        false
    }

    fn square_tile_tex(&mut self, card_id: &str) -> Option<TextureId> {
        if card_id.is_empty() {
            return None;
        }
        let art_key = canonical_art_key(card_id);
        self.clock += 1;
        let now = self.clock;
        if let Some(entry) = self.square_tiles.get_mut(&art_key) {
            entry.last_used = now;
            return entry.texture.as_ref().map(TextureHandle::id);
        }
        self.enqueue_square_tile(card_id, MAX_TILE_PENDING);
        None
    }

    fn pump_warm_queue(&mut self) {
        while self.hero_portrait_pending.len() < WARM_HERO_INFLIGHT
            && let Some(id) = self.warm_heroes.pop_front()
        {
            if self.hero_portraits.contains_key(&id) || self.hero_portrait_pending.contains(&id) {
                continue;
            }
            if !self.enqueue_hero_portrait(&id, WARM_HERO_INFLIGHT) {
                self.warm_heroes.push_front(id);
                break;
            }
        }

        while self.portrait_pending.len() < WARM_PORTRAIT_INFLIGHT
            && let Some((card_id, name)) = self.warm_portraits.pop_front()
        {
            let key = canonical_art_key(&card_id);
            if key.is_empty()
                || self.portraits.contains_key(&key)
                || self.portrait_pending.contains(&key)
            {
                continue;
            }
            if !self.enqueue_portrait_art(&card_id, &name, WARM_PORTRAIT_INFLIGHT) {
                self.warm_portraits.push_front((card_id, name));
                break;
            }
        }

        while self.tile_pending.len() < WARM_TILE_INFLIGHT
            && let Some(card_id) = self.warm_tiles.pop_front()
        {
            let key = canonical_art_key(&card_id);
            if key.is_empty()
                || self.square_tiles.contains_key(&key)
                || self.tile_pending.contains(&key)
            {
                continue;
            }
            if !self.enqueue_square_tile(&card_id, WARM_TILE_INFLIGHT) {
                self.warm_tiles.push_front(card_id);
                break;
            }
        }
    }

    fn push_warm_hero(&mut self, hero_card_id: &str, front: bool) {
        if hero_card_id.is_empty()
            || self.hero_portraits.contains_key(hero_card_id)
            || self.hero_portrait_pending.contains(hero_card_id)
            || self.warm_heroes.iter().any(|k| k == hero_card_id)
        {
            return;
        }
        if self.hero_portrait_pending.len() + self.warm_heroes.len() >= WARM_HERO_CAP {
            if front && !self.warm_heroes.is_empty() {
                self.warm_heroes.pop_back();
            } else {
                return;
            }
        }
        if front {
            self.warm_heroes.push_front(hero_card_id.to_owned());
        } else {
            self.warm_heroes.push_back(hero_card_id.to_owned());
        }
    }

    fn push_warm_portrait(&mut self, card_id: &str, name: &str, front: bool) {
        if card_id.is_empty() {
            return;
        }
        let key = canonical_art_key(card_id);
        if key.is_empty()
            || self.portraits.contains_key(&key)
            || self.portrait_pending.contains(&key)
            || self
                .warm_portraits
                .iter()
                .any(|(c, _)| canonical_art_key(c) == key)
        {
            return;
        }
        if self.portrait_pending.len() + self.warm_portraits.len() >= WARM_PORTRAIT_CAP {
            if front && !self.warm_portraits.is_empty() {
                self.warm_portraits.pop_back();
            } else {
                return;
            }
        }
        let item = (card_id.to_owned(), name.to_owned());
        if front {
            self.warm_portraits.push_front(item);
        } else {
            self.warm_portraits.push_back(item);
        }
    }

    fn push_warm_tile(&mut self, card_id: &str, front: bool) {
        if card_id.is_empty() {
            return;
        }
        let key = canonical_art_key(card_id);
        if key.is_empty()
            || self.square_tiles.contains_key(&key)
            || self.tile_pending.contains(&key)
            || self.warm_tiles.iter().any(|c| canonical_art_key(c) == key)
        {
            return;
        }
        if self.tile_pending.len() + self.warm_tiles.len() >= WARM_TILE_CAP {
            if front && !self.warm_tiles.is_empty() {
                self.warm_tiles.pop_back();
            } else {
                return;
            }
        }
        if front {
            self.warm_tiles.push_front(card_id.to_owned());
        } else {
            self.warm_tiles.push_back(card_id.to_owned());
        }
    }

    fn warm_minions(&mut self, board: &[Minion], front: bool) {
        for m in board {
            if let Some(ref cid) = m.card_id {
                let name = self.card_name(cid);
                self.push_warm_portrait(cid, &name, front);
            }
        }
    }

    /// Pre-warms hero, final-board minions, modifiers, and optionally latest round art for one match.
    pub fn warm_match_record(
        &mut self,
        rec: &MatchRecord,
        include_latest_round: bool,
        front: bool,
    ) {
        self.push_warm_hero(&rec.hero_card_id, front);
        self.warm_minions(&rec.final_board, front);
        for md in &rec.modifiers {
            if md.side == CombatSide::Friendly {
                self.push_warm_tile(&md.card_id, front);
            }
        }
        if include_latest_round && let Some(round) = rec.rounds.last() {
            self.push_warm_hero(&round.opponent_hero_id, front);
            self.warm_minions(&round.friendly_board, front);
            self.warm_minions(&round.opponent_board, front);
        }
        if front {
            self.pump_warm_queue();
        }
    }

    /// Non-blocking pre-warming for the most recent matches after history finishes loading.
    #[allow(dead_code)]
    pub fn warm_matches(&mut self, records: &[MatchRecord]) {
        for (idx, rec) in records.iter().take(WARM_MATCH_LIMIT).enumerate() {
            self.warm_match_record(rec, idx < 2, false);
        }
        self.pump_warm_queue();
    }

    /// Non-blocking pre-warming for the most recent Tier A match summaries.
    pub fn warm_match_summaries(&mut self, entries: &[Arc<super::models::MatchSummaryEntry>]) {
        for entry in entries.iter().take(WARM_MATCH_LIMIT) {
            self.push_warm_hero(&entry.hero_card_id, false);
            self.warm_minions(&entry.final_board, false);
            for cid in &entry.friendly_mods {
                self.push_warm_tile(cid, false);
            }
        }
        self.pump_warm_queue();
    }

    /// Priority pre-warming when a match detail pane is opened.
    pub fn warm_match_detail(&mut self, detail: &super::models::MatchDetailEntry) {
        for r in &detail.rounds {
            self.push_warm_hero(&r.opponent_hero_id, false);
        }
        if let Some(last) = detail.rounds.last() {
            self.warm_minions(&last.friendly_board, true);
            self.warm_minions(&last.opponent_board, true);
        }
        self.pump_warm_queue();
    }

    /// Priority pre-warming for the live Simulator heroes, hero powers, modifiers, and boards.
    pub fn warm_live_sim(&mut self, sim: &LiveSimPayload) {
        self.push_warm_hero(&sim.friendly_hero_card_id, true);
        self.push_warm_hero(&sim.opponent_hero_card_id, true);
        if let Some(ref hp) = sim.friendly_hero_power {
            self.push_warm_tile(hp, true);
        }
        if let Some(ref hp) = sim.opponent_hero_power {
            self.push_warm_tile(hp, true);
        }
        for cid in &sim.friendly_modifiers {
            self.push_warm_tile(cid, true);
        }
        for cid in &sim.opponent_modifiers {
            self.push_warm_tile(cid, true);
        }
        self.warm_minions(&sim.friendly_board, true);
        self.warm_minions(&sim.opponent_board, true);
        self.pump_warm_queue();
    }

    fn lookup_rules_text(&self, card_id: &str, golden: bool) -> Option<String> {
        let base = base_card_id(card_id);
        let mut keys: Vec<String> = Vec::new();
        if golden {
            let card = self.lookup_card(card_id);
            let already_golden_id = !card_id.is_empty()
                && (card_id.ends_with("_G")
                    || card.is_some_and(|c| c.id == card_id && c.normal_dbf_id.is_some()));
            if already_golden_id {
                keys.push(card_id.to_owned());
            }
            if let Some(card) = card
                && let Some(gdbf) = card.golden_dbf_id
                && let Some(&gidx) = self.dbf_index.get(&gdbf)
                && let Some(gcard) = self.cards.get(gidx)
            {
                keys.push(gcard.id.clone());
            }
            if !base.is_empty() {
                keys.push(format!("{base}_G"));
            }
        }
        for cand in self.candidate_card_ids_with_catalog(card_id) {
            if !keys.iter().any(|k| k == &cand) {
                keys.push(cand);
            }
        }
        for key in keys {
            if let Some(raw) = self.card_texts.get(&key) {
                let cleaned = clean_hs_card_text(raw);
                if !cleaned.is_empty() {
                    return Some(cleaned);
                }
            }
        }
        None
    }

    fn describe_card(
        &self,
        card_id: &str,
        minion: &Minion,
    ) -> (Option<u8>, Option<String>, String) {
        let base = base_card_id(card_id);
        let golden = minion.golden == Some(true) || card_id.ends_with("_G");
        let card = self.lookup_card(card_id);
        let tier = minion
            .tavern_tier
            .or_else(|| card.and_then(|c| c.tier))
            .or_else(|| {
                self.token_entries
                    .get(card_id)
                    .or_else(|| self.token_entries.get(base))
                    .and_then(|e| e.tier)
            });
        let tribe_label = card.filter(|c| !c.races.is_empty()).map(|c| {
            c.races
                .iter()
                .map(|r| pretty_race(r))
                .collect::<Vec<_>>()
                .join(" / ")
        });
        let rules = if let Some(text) = self.lookup_rules_text(card_id, golden) {
            text
        } else if !minion.keywords.is_empty() {
            minion
                .keywords
                .iter()
                .map(|k| pretty_keyword(k))
                .collect::<Vec<_>>()
                .join(", ")
        } else if let Some(c) = card
            && !c.mechanics.is_empty()
        {
            c.mechanics
                .iter()
                .map(|k| pretty_keyword(k))
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            t("Battlegrounds Minion", "Существо Полей сражений").to_owned()
        };
        (tier, tribe_label, rules)
    }

    fn paint_unity_card_with_live_stats(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        unity_tex: TextureId,
        minion: &Minion,
        golden: bool,
    ) {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(unity_tex, rect, uv, Color32::WHITE);

        let (base_atk, base_hp) =
            self.base_stats_for_minion(minion.card_id.as_deref().unwrap_or(""), golden);
        let w = rect.width();
        let h = rect.height();
        let is_elite = (w / h.max(1.0)) < 0.708;

        if let Some(live_atk) = minion.attack
            && Some(live_atk) != base_atk
        {
            let atk_str = format_stat(Some(live_atk), 80.0);
            let atk_cx = rect.left() + (if is_elite { 0.1500 } else { 0.1535 }) * w;
            let atk_cy = rect.top() + 0.918 * h;
            let atk_w = (if is_elite { 0.276 } else { 0.282 }) * w;
            let atk_h = atk_w * (173.0 / 154.0);
            let atk_rect = Rect::from_min_size(
                Pos2::new(atk_cx - atk_w * 0.585, atk_cy - atk_h * 0.584),
                Vec2::new(atk_w, atk_h),
            );
            let atk_layer = if golden {
                UiLayer::AttackPremium
            } else {
                UiLayer::AttackNormal
            };
            if let Some(tex) = self.layer(atk_layer) {
                painter.image(tex, atk_rect, uv, Color32::WHITE);
            }
            outlined_hs_text(
                painter,
                Pos2::new(atk_cx, atk_cy + h * 0.008),
                &atk_str,
                hs_title(hs_card_stat_font_size(w, &atk_str)),
                hs_card_stat_color(live_atk, base_atk),
                hs_card_stat_stroke(&atk_str),
            );
        }

        if let Some(live_hp) = minion.health
            && Some(live_hp) != base_hp
        {
            let hp_str = format_stat(Some(live_hp), 80.0);
            let hp_cx = rect.left() + (if is_elite { 0.8770 } else { 0.8965 }) * w;
            let hp_cy = rect.top() + 0.908 * h;
            let hp_w = (if is_elite { 0.222 } else { 0.230 }) * w;
            let hp_h = hp_w * (164.0 / 109.0);
            let hp_rect = Rect::from_min_size(
                Pos2::new(hp_cx - hp_w * 0.445, hp_cy - hp_h * 0.546),
                Vec2::new(hp_w, hp_h),
            );
            let hp_layer = if golden {
                UiLayer::HealthPremium
            } else {
                UiLayer::HealthNormal
            };
            if let Some(tex) = self.layer(hp_layer) {
                painter.image(tex, hp_rect, uv, Color32::WHITE);
            }
            outlined_hs_text(
                painter,
                Pos2::new(hp_cx, hp_cy + h * 0.014),
                &hp_str,
                hs_title(hs_card_stat_font_size(w, &hp_str)),
                hs_card_stat_color(live_hp, base_hp),
                hs_card_stat_stroke(&hp_str),
            );
        }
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
        tribe_label: Option<&str>,
        rules_text: &str,
        golden: bool,
        art_tex: Option<TextureId>,
    ) {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let w = rect.width();

        let art_rect = relative(rect, 0.160, 0.032, 0.71, 0.545);
        if let Some(tex) = art_tex {
            painter.image(tex, art_rect, uv, Color32::WHITE);
        } else {
            painter.add(Shape::ellipse_filled(
                art_rect.center(),
                art_rect.size() * 0.48,
                Color32::from_rgb(30, 26, 23),
            ));
        }

        if golden {
            if let Some(tex) = self.layer(UiLayer::BasePremium) {
                painter.image(tex, rect, uv, Color32::WHITE);
            } else {
                painter.rect(
                    rect,
                    CornerRadius::ZERO,
                    Color32::from_rgb(0x1E, 0x18, 0x10),
                    Stroke::new(2.0, Color32::from_rgb(224, 174, 73)),
                    StrokeKind::Inside,
                );
            }
            if let Some(tex) = self.layer(UiLayer::FramePremium) {
                painter.image(
                    tex,
                    relative(rect, 0.297, 0.598, 0.438, 0.402),
                    uv,
                    Color32::WHITE,
                );
            }
            let is_elite = self
                .candidate_card_ids_with_catalog(base)
                .iter()
                .any(|c| ELITE_IDS.contains(&c.as_str()));
            if is_elite && let Some(tex) = self.layer(UiLayer::ElitePremium) {
                let dragon_w = w * 0.90;
                let dragon_h = dragon_w * (295.0 / 420.0);
                let dragon_rect = Rect::from_min_size(
                    Pos2::new(rect.left() + w * 0.22, rect.top() - rect.height() * 0.045),
                    Vec2::new(dragon_w, dragon_h),
                );
                painter.image(tex, dragon_rect, uv, Color32::WHITE);
            }
        } else if let Some(tex) = self.layer(UiLayer::FrameNormal) {
            painter.image(tex, rect, uv, Color32::WHITE);
        } else {
            painter.rect(
                rect,
                CornerRadius::ZERO,
                BG_BLACK,
                Stroke::new(1.0, Color32::from_rgb(0x40, 0x40, 0x40)),
                StrokeKind::Inside,
            );
        }

        let name_rect = relative(rect, 0.03, 0.470, 0.94, 0.150);
        let name_layer = if golden {
            UiLayer::NamePremium
        } else {
            UiLayer::NameNormal
        };
        if let Some(tex) = self.layer(name_layer) {
            painter.image(tex, name_rect, uv, Color32::WHITE);
        }
        paint_curved_card_name(painter, name_rect, name);

        let rules_rect = if tribe_label.is_some() {
            relative(rect, 0.135, 0.664, 0.73, 0.214)
        } else {
            relative(rect, 0.135, 0.664, 0.73, 0.246)
        };
        let rules_color = if golden {
            Color32::from_rgb(0xF5, 0xF0, 0xDE)
        } else {
            Color32::from_rgb(0x1C, 0x18, 0x13)
        };
        paint_fitted_rules(painter, rules_rect, rules_text, rules_color);

        if let Some(t @ 1..=7) = tier {
            let tier_w = w * 0.280;
            let tier_rect = Rect::from_min_size(
                Pos2::new(rect.left() - w * 0.054, rect.top() + rect.height() * 0.008),
                Vec2::new(tier_w, tier_w * (134.0 / 129.0)),
            );
            if let Some(tex) = self.layer(TIERS[usize::from(t - 1)]) {
                painter.image(tex, tier_rect, uv, Color32::WHITE);
            } else {
                keyword_pip(
                    painter,
                    tier_rect.center(),
                    &t.to_string(),
                    w * 0.6,
                    Color32::from_rgb(217, 167, 74),
                );
            }
        }

        if let Some(tribe) = tribe_label {
            let race_box = relative(rect, 0.14, 0.894, 0.72, 0.096);
            let race_layer = if golden {
                UiLayer::RacePremium
            } else {
                UiLayer::RaceNormal
            };
            if let Some(tex) = self.layer(race_layer) {
                painter.image(tex, race_box, uv, Color32::WHITE);
            }
            if let Some((top_tribe, bot_tribe)) = tribe.split_once(" / ") {
                let line_font = hs_title(w * 0.052);
                outlined_hs_text(
                    painter,
                    Pos2::new(
                        race_box.center().x,
                        race_box.top() + race_box.height() * 0.34,
                    ),
                    top_tribe,
                    line_font.clone(),
                    Color32::WHITE,
                    1.0,
                );
                outlined_hs_text(
                    painter,
                    Pos2::new(
                        race_box.center().x,
                        race_box.top() + race_box.height() * 0.72,
                    ),
                    bot_tribe,
                    line_font,
                    Color32::WHITE,
                    1.0,
                );
            } else {
                outlined_hs_text(
                    painter,
                    race_box.center() + Vec2::new(0.0, 1.0),
                    tribe,
                    hs_title(w * 0.068),
                    Color32::WHITE,
                    1.1,
                );
            }
        }

        let (base_atk, base_hp) =
            self.base_stats_for_minion(minion.card_id.as_deref().unwrap_or(base), golden);
        let atk_str = format_stat(minion.attack, 80.0);
        let hp_str = format_stat(minion.health, 80.0);
        let atk_color = minion
            .attack
            .map_or(Color32::WHITE, |v| hs_card_stat_color(v, base_atk));
        let hp_color = minion
            .health
            .map_or(Color32::WHITE, |v| hs_card_stat_color(v, base_hp));

        let h = rect.height();
        let stat_ref_w = w * 1.12;
        let atk_cx = rect.left() + 0.085 * w;
        let atk_cy = rect.top() + 0.942 * h;
        let atk_w = w * 0.315;
        let atk_h = atk_w * (173.0 / 154.0);
        let atk_rect = Rect::from_min_size(
            Pos2::new(atk_cx - atk_w * 0.585, atk_cy - atk_h * 0.584),
            Vec2::new(atk_w, atk_h),
        );
        let atk_layer = if golden {
            UiLayer::AttackPremium
        } else {
            UiLayer::AttackNormal
        };
        if let Some(tex) = self.layer(atk_layer) {
            painter.image(tex, atk_rect, uv, Color32::WHITE);
        }
        outlined_hs_text(
            painter,
            Pos2::new(atk_cx, atk_cy + h * 0.008),
            &atk_str,
            hs_title(hs_card_stat_font_size(stat_ref_w, &atk_str)),
            atk_color,
            hs_card_stat_stroke(&atk_str),
        );

        let hp_cx = rect.left() + 0.930 * w;
        let hp_cy = rect.top() + 0.932 * h;
        let hp_w = w * 0.258;
        let hp_h = hp_w * (164.0 / 109.0);
        let hp_rect = Rect::from_min_size(
            Pos2::new(hp_cx - hp_w * 0.445, hp_cy - hp_h * 0.546),
            Vec2::new(hp_w, hp_h),
        );
        let hp_layer = if golden {
            UiLayer::HealthPremium
        } else {
            UiLayer::HealthNormal
        };
        if let Some(tex) = self.layer(hp_layer) {
            painter.image(tex, hp_rect, uv, Color32::WHITE);
        }
        outlined_hs_text(
            painter,
            Pos2::new(hp_cx, hp_cy + h * 0.014),
            &hp_str,
            hs_title(hs_card_stat_font_size(stat_ref_w, &hp_str)),
            hp_color,
            hs_card_stat_stroke(&hp_str),
        );
    }
}

pub fn base_card_id(id: &str) -> &str {
    id.strip_suffix("_G").unwrap_or(id)
}

pub fn strip_skin_suffix(card_id: &str) -> &str {
    match card_id.split_once("_SKIN_") {
        Some((prefix, _)) => prefix,
        None => card_id,
    }
}

fn canonical_art_key(card_id: &str) -> String {
    strip_skin_suffix(base_card_id(card_id)).to_owned()
}

fn candidate_card_ids(card_id: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(3);
    let base = base_card_id(card_id);
    let skin_base = strip_skin_suffix(base);
    for cand in [card_id, base, skin_base] {
        if !cand.is_empty() && !out.iter().any(|existing| existing == cand) {
            out.push(cand.to_owned());
        }
    }
    out
}

fn loading_silhouette(dark_mode: bool) -> Color32 {
    if dark_mode {
        Color32::from_rgb(0x14, 0x14, 0x14)
    } else {
        Color32::from_rgb(0xE6, 0xE2, 0xD8)
    }
}

fn fit_token_stat_font_size(
    painter: &egui::Painter,
    atk: &str,
    hp: &str,
    width: f32,
    (atk_x, hp_x): (f32, f32),
    stroke_r: f32,
    initial_size: f32,
) -> f32 {
    let center_gap = (hp_x - atk_x) * width;
    let min_clear = (width * 0.10).max(5.0);
    let left_edge_room = (atk_x * width - 1.0).max(2.0);
    let right_edge_room = ((1.0 - hp_x) * width - 1.0).max(2.0);
    let mut font_size = initial_size;
    for _ in 0..5 {
        let atk_w = painter
            .layout_no_wrap(atk.to_owned(), hs_title(font_size), Color32::WHITE)
            .size()
            .x;
        let hp_w = painter
            .layout_no_wrap(hp.to_owned(), hs_title(font_size), Color32::WHITE)
            .size()
            .x;
        let span_ratio =
            (atk_w * 0.5 + hp_w * 0.5 + stroke_r * 2.0 + min_clear) / center_gap.max(1.0);
        let left_ratio = (atk_w * 0.5 + stroke_r) / left_edge_room;
        let right_ratio = (hp_w * 0.5 + stroke_r) / right_edge_room;
        let max_ratio = span_ratio.max(left_ratio).max(right_ratio);
        if max_ratio <= 1.0 {
            break;
        }
        font_size = (font_size / (max_ratio * 1.04)).max(width * 0.065);
    }
    font_size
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

fn resolve_assets_dir() -> Option<PathBuf> {
    let has_runtime_assets = |dir: &Path| {
        dir.join("cards/card_portraits.bin").is_file()
            || dir.join("overlay/bgs_cards.bin").is_file()
    };
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..4 {
            let Some(dir) = cur else { break };
            for rel in ["assets", "bg-overlay-ui/assets"] {
                let candidate = dir.join(rel);
                if has_runtime_assets(&candidate) {
                    return Some(candidate);
                }
            }
            cur = dir.parent();
        }
    }
    for rel in ["bg-overlay-ui/assets", "assets"] {
        let candidate = PathBuf::from(rel);
        if has_runtime_assets(&candidate) {
            return Some(candidate);
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
    if manifest.is_dir() {
        return Some(manifest);
    }
    None
}

fn resolve_bgs_cache_dir() -> Option<PathBuf> {
    let dir = CinderConfig::bgs_cache_dir();
    if dir == Path::new("./bgs_cache") || dir == Path::new("bgs_cache") {
        return None;
    }
    Some(dir)
}

fn load_asset_index<T: serde::de::DeserializeOwned>(
    root: Option<&Path>,
    relative: &str,
) -> HashMap<String, T> {
    root.and_then(|root| read_json_index(&root.join(relative)))
        .unwrap_or_default()
}

fn read_json_index<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let raw = fs::read(path).ok()?;
    serde_json::from_slice(&raw).ok()
}

fn read_range(file: &mut File, start: u64, end: u64) -> Option<Vec<u8>> {
    let len = usize::try_from(end.checked_sub(start)?).ok()?;
    if len == 0 || len > MAX_READ_BYTES {
        return None;
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = vec![0u8; len];
    file.read_exact(&mut buf).ok()?;
    Some(buf)
}

fn request_ui_repaint(ctx: &egui::Context) {
    if crate::hdt_overlay::assets::is_root_companion_visible() {
        ctx.request_repaint_of(ViewportId::ROOT);
    }
    crate::hdt_overlay::assets::request_repaint_registered_overlays(ctx);
}

fn decode_png_rgba(bytes: &[u8], mask_oval: bool) -> Option<ColorImage> {
    let mut rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    if mask_oval {
        oval_mask(&mut rgba);
    }
    Some(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

fn alpha_trim_rgba(rgba: &RgbaImage) -> RgbaImage {
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return rgba.clone();
    }
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0_u32;
    let mut max_y = 0_u32;
    let mut found = false;
    for (x, y, px) in rgba.enumerate_pixels() {
        if px[3] > 8 {
            found = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    if !found {
        return rgba.clone();
    }
    let tw = max_x - min_x + 1;
    let th = max_y - min_y + 1;
    if tw < 8 || th < 8 {
        return rgba.clone();
    }
    image::imageops::crop_imm(rgba, min_x, min_y, tw, th).to_image()
}

fn decode_card_render_png(bytes: &[u8]) -> Option<ColorImage> {
    let rgba = image::load_from_memory(bytes).ok()?.to_rgba8();
    let trimmed = alpha_trim_rgba(&rgba);
    let final_rgba = if trimmed.width() > RENDER_MAX_W {
        image::DynamicImage::ImageRgba8(trimmed)
            .resize(RENDER_MAX_W, 2048, FilterType::Triangle)
            .to_rgba8()
    } else {
        trimmed
    };
    Some(ColorImage::from_rgba_unmultiplied(
        [final_rgba.width() as usize, final_rgba.height() as usize],
        final_rgba.as_raw(),
    ))
}

fn trim_white_pillarbox(img: &image::DynamicImage) -> image::DynamicImage {
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    if w < 16 || h < 16 {
        return img.clone();
    }
    let is_near_white = |x: u32, y: u32| -> bool {
        let p = rgb.get_pixel(x, y);
        p[0] > 235 && p[1] > 235 && p[2] > 235
    };

    let mut lx = 0_u32;
    while lx < w / 3 {
        let white = (0..h).filter(|&y| is_near_white(lx, y)).count() as u32;
        if white * 100 < h * 82 {
            break;
        }
        lx += 1;
    }

    let mut rx = w - 1;
    while rx >= (2 * w) / 3 {
        let white = (0..h).filter(|&y| is_near_white(rx, y)).count() as u32;
        if white * 100 < h * 82 {
            break;
        }
        rx -= 1;
    }

    let mut ty = 0_u32;
    while ty < h / 4 {
        let white = (0..w).filter(|&x| is_near_white(x, ty)).count() as u32;
        if white * 100 < w * 82 {
            break;
        }
        ty += 1;
    }

    let mut by = h - 1;
    while by >= (3 * h) / 4 {
        let white = (0..w).filter(|&x| is_near_white(x, by)).count() as u32;
        if white * 100 < w * 82 {
            break;
        }
        by -= 1;
    }

    if lx > 0 {
        lx = lx.saturating_add(2);
    }
    if rx < w - 1 {
        rx = rx.saturating_sub(2);
    }
    if ty > 0 {
        ty = ty.saturating_add(2);
    }
    if by < h - 1 {
        by = by.saturating_sub(2);
    }

    if rx > lx && by > ty {
        let tw = rx - lx + 1;
        let th = by - ty + 1;
        if tw >= (w * 45) / 100 && th >= (h * 45) / 100 {
            return img.crop_imm(lx, ty, tw, th);
        }
    }
    img.clone()
}

fn decode_portrait_image(bytes: &[u8], _crop_token: bool, mask_oval: bool) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let trimmed = trim_white_pillarbox(&img);
    let mut rgba = if mask_oval {
        trimmed
            .resize_to_fill(PORTRAIT_MAX_W, PORTRAIT_MAX_H, FilterType::Triangle)
            .to_rgba8()
    } else {
        trimmed
            .resize_to_fill(TILE_MAX_SIZE, TILE_MAX_SIZE, FilterType::Triangle)
            .to_rgba8()
    };
    if mask_oval {
        oval_mask(&mut rgba);
    }
    Some(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

fn oval_mask(rgba: &mut RgbaImage) {
    let (w, h) = rgba.dimensions();
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let rx = w as f32 * 0.495;
    let ry = h as f32 * 0.495;
    for (x, y, px) in rgba.enumerate_pixels_mut() {
        let dx = (x as f32 + 0.5 - cx) / rx;
        let dy = (y as f32 + 0.5 - cy) / ry;
        let dist = dx * dx + dy * dy;
        if dist >= 1.0 {
            px[3] = 0;
        } else if dist > 0.96 {
            let fade = ((1.0 - dist) / 0.04).clamp(0.0, 1.0);
            px[3] = (px[3] as f32 * fade).round() as u8;
        }
    }
}

fn try_local_cache_portrait(
    dir: Option<&Path>,
    candidates: &[String],
    mask_oval: bool,
) -> Option<ColorImage> {
    for cand in candidates {
        let cache_name = format!("port_{cand}.jpg");
        if let Some(bytes) = load_cached_file(dir, &cache_name)
            && let Some(ci) = decode_portrait_image(&bytes, false, mask_oval)
        {
            return Some(ci);
        }
    }
    None
}

fn decode_hero_portrait_png(bytes: &[u8]) -> Option<ColorImage> {
    let rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let trimmed = alpha_trim_rgba(&rgba);
    let final_rgba = if trimmed.width() > 160 {
        image::DynamicImage::ImageRgba8(trimmed)
            .resize(160, 512, FilterType::Triangle)
            .to_rgba8()
    } else {
        trimmed
    };
    Some(ColorImage::from_rgba_unmultiplied(
        [final_rgba.width() as usize, final_rgba.height() as usize],
        final_rgba.as_raw(),
    ))
}

pub(crate) fn hero_portrait_url_paths(candidates: &[String]) -> Vec<(String, String, bool)> {
    let mut out = Vec::with_capacity(candidates.len() * 2);
    for cand in candidates {
        if !cand.is_empty() {
            out.push((
                format!("/v1/heroes/latest/256x/{cand}.png"),
                format!("hero_{cand}.png"),
                true,
            ));
        }
    }
    for cand in candidates {
        if !cand.is_empty() {
            out.push((
                format!("/v1/256x/{cand}.jpg"),
                format!("port_{cand}.jpg"),
                false,
            ));
        }
    }
    out
}

fn try_local_cache_hero_portrait(dir: Option<&Path>, candidates: &[String]) -> Option<ColorImage> {
    for cand in candidates {
        let cache_name = format!("hero_{cand}.png");
        if let Some(bytes) = load_cached_file(dir, &cache_name)
            && let Some(ci) = decode_hero_portrait_png(&bytes)
        {
            return Some(ci);
        }
    }
    None
}

fn fetch_hero_portrait_with_cache(
    client: &mut WinHttpPoolClient,
    dir: Option<&Path>,
    candidates: &[String],
) -> (Option<ColorImage>, Option<(String, FetchFailKind)>) {
    if let Some(ci) = try_local_cache_hero_portrait(dir, candidates) {
        return (Some(ci), None);
    }
    let mut last_failure: Option<(String, FetchFailKind)> = None;
    for (path, cache_file, is_framed_png) in hero_portrait_url_paths(candidates) {
        if !is_framed_png
            && let Some(bytes) = load_cached_file(dir, &cache_file)
            && let Some(ci) = decode_portrait_image(&bytes, false, true)
        {
            return (Some(ci), None);
        }
        let full_url = format!("https://art.hearthstonejson.com{path}");
        match client.fetch_https_bytes(&path) {
            Ok(bytes) => {
                let decoded = if is_framed_png {
                    decode_hero_portrait_png(&bytes)
                } else {
                    decode_portrait_image(&bytes, false, true)
                };
                if let Some(ci) = decoded {
                    write_cached_file(dir, &cache_file, &bytes);
                    return (Some(ci), None);
                }
            }
            Err(kind) => {
                if kind == FetchFailKind::Network
                    || last_failure
                        .as_ref()
                        .is_none_or(|(_, prev)| *prev != FetchFailKind::Network)
                {
                    last_failure = Some((full_url, kind));
                }
            }
        }
    }
    (None, last_failure)
}

fn try_local_cache_render(
    dir: Option<&Path>,
    candidates: &[String],
    lang: Language,
) -> Option<ColorImage> {
    for cand in candidates {
        let cache_name = render_cache_filename(cand, lang);
        if let Some(bytes) = load_cached_file(dir, &cache_name)
            && let Some(ci) = decode_card_render_png(&bytes)
        {
            return Some(ci);
        }
    }
    None
}

fn fetch_portrait_with_cache(
    client: &mut WinHttpPoolClient,
    dir: Option<&Path>,
    candidates: &[String],
    mask_oval: bool,
) -> (Option<ColorImage>, Option<(String, FetchFailKind)>) {
    if let Some(ci) = try_local_cache_portrait(dir, candidates, mask_oval) {
        return (Some(ci), None);
    }
    let mut last_failure: Option<(String, FetchFailKind)> = None;
    for cand in candidates {
        let path = format!("/v1/256x/{cand}.jpg");
        let full_url = format!("https://art.hearthstonejson.com{path}");
        match client.fetch_https_bytes(&path) {
            Ok(bytes) => {
                if let Some(ci) = decode_portrait_image(&bytes, false, mask_oval) {
                    write_cached_file(dir, &format!("port_{cand}.jpg"), &bytes);
                    return (Some(ci), None);
                }
            }
            Err(kind) => {
                if kind == FetchFailKind::Network
                    || last_failure
                        .as_ref()
                        .is_none_or(|(_, prev)| *prev != FetchFailKind::Network)
                {
                    last_failure = Some((full_url, kind));
                }
            }
        }
    }
    (None, last_failure)
}

#[cfg_attr(not(test), allow(dead_code))]
fn render_url_paths(cand: &str) -> Vec<String> {
    hsjson_render_paths(cand, Language::En)
}

fn fetch_render_with_cache(
    client: &mut WinHttpPoolClient,
    dir: Option<&Path>,
    candidates: &[String],
    lang: Language,
) -> (Option<ColorImage>, Option<(String, FetchFailKind)>) {
    if let Some(ci) = try_local_cache_render(dir, candidates, lang) {
        return (Some(ci), None);
    }
    let mut last_failure: Option<(String, FetchFailKind)> = None;
    for cand in candidates {
        for path in hsjson_render_paths(cand, lang) {
            let full_url = format!("https://art.hearthstonejson.com{path}");
            match client.fetch_https_bytes(&path) {
                Ok(bytes) => {
                    if let Some(ci) = decode_card_render_png(&bytes) {
                        let cache_lang = if path.contains("/enUS/") && lang != Language::En {
                            Language::En
                        } else {
                            lang
                        };
                        write_cached_file(dir, &render_cache_filename(cand, cache_lang), &bytes);
                        return (Some(ci), None);
                    }
                }
                Err(kind) => {
                    if kind == FetchFailKind::Network
                        || last_failure
                            .as_ref()
                            .is_none_or(|(_, prev)| *prev != FetchFailKind::Network)
                    {
                        last_failure = Some((full_url, kind));
                    }
                }
            }
        }
    }
    (None, last_failure)
}

fn touch_disk_cache_mtime(path: &Path, min_age: std::time::Duration) {
    let should_touch = if min_age.is_zero() {
        true
    } else {
        fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_none_or(|age| age >= min_age)
    };
    if should_touch && let Ok(file) = fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

fn load_cached_file(dir: Option<&Path>, file_name: &str) -> Option<Vec<u8>> {
    let path = dir?.join(file_name);
    let bytes = fs::read(&path).ok()?;
    touch_disk_cache_mtime(&path, DISK_LRU_TOUCH_AGE);
    Some(bytes)
}

fn write_cached_file(dir: Option<&Path>, file_name: &str, bytes: &[u8]) {
    let Some(dir) = dir else {
        return;
    };
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = dir.join(file_name);
    if path.exists() {
        return;
    }
    let _ = fs::write(&path, bytes);
    enforce_disk_cache_cap(dir, MAX_DISK_CACHE_BYTES);
}

#[cfg(windows)]
mod winhttp_pool {
    use super::MAX_READ_BYTES;
    use core::ffi::c_void;
    use std::ptr::{null, null_mut};

    type HInternet = *mut c_void;

    const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            psz_agent_w: *const u16,
            dw_access_type: u32,
            psz_proxy_w: *const u16,
            psz_proxy_bypass_w: *const u16,
            dw_flags: u32,
        ) -> HInternet;
        fn WinHttpSetTimeouts(
            h_internet: HInternet,
            n_resolve_timeout: i32,
            n_connect_timeout: i32,
            n_send_timeout: i32,
            n_receive_timeout: i32,
        ) -> i32;
        fn WinHttpConnect(
            h_session: HInternet,
            pswz_server_name: *const u16,
            n_server_port: u16,
            dw_reserved: u32,
        ) -> HInternet;
        fn WinHttpOpenRequest(
            h_connect: HInternet,
            pwsz_verb: *const u16,
            pwsz_object_name: *const u16,
            pwsz_version: *const u16,
            pwsz_referrer: *const u16,
            ppwsz_accept_types: *const *const u16,
            dw_flags: u32,
        ) -> HInternet;
        fn WinHttpSendRequest(
            h_request: HInternet,
            lpsz_headers: *const u16,
            dw_headers_length: u32,
            lp_optional: *const c_void,
            dw_optional_length: u32,
            dw_total_length: u32,
            dw_context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(h_request: HInternet, lp_reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            h_request: HInternet,
            dw_info_level: u32,
            pwsz_name: *const u16,
            lp_buffer: *mut c_void,
            lpdw_buffer_length: *mut u32,
            lpdw_index: *mut u32,
        ) -> i32;
        fn WinHttpReadData(
            h_request: HInternet,
            lp_buffer: *mut c_void,
            dw_number_of_bytes_to_read: u32,
            lpdw_number_of_bytes_read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(h_internet: HInternet) -> i32;
    }

    struct HandleGuard(HInternet);
    // WinHTTP handles created with synchronous access can be owned by one worker thread safely.
    unsafe impl Send for HandleGuard {}
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    enum FetchErr {
        HttpStatus(u32),
        #[allow(dead_code)]
        Transport(u32),
    }

    struct KeepAliveConn {
        _session: HandleGuard,
        conn: HandleGuard,
    }

    impl KeepAliveConn {
        fn connect(host: &str) -> Result<Self, u32> {
            let agent_w = to_wide("TavernTrace-Cinder/1.0");
            let host_w = to_wide(host);

            let mut session = unsafe {
                WinHttpOpen(
                    agent_w.as_ptr(),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    null(),
                    null(),
                    0,
                )
            };
            if session.is_null() {
                session = unsafe {
                    WinHttpOpen(
                        agent_w.as_ptr(),
                        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                        null(),
                        null(),
                        0,
                    )
                };
            }
            if session.is_null() {
                return Err(last_err());
            }
            let session_guard = HandleGuard(session);

            unsafe {
                WinHttpSetTimeouts(session_guard.0, 4000, 4000, 4000, 4000);
            }

            let conn = unsafe {
                WinHttpConnect(
                    session_guard.0,
                    host_w.as_ptr(),
                    INTERNET_DEFAULT_HTTPS_PORT,
                    0,
                )
            };
            if conn.is_null() {
                return Err(last_err());
            }

            Ok(Self {
                _session: session_guard,
                conn: HandleGuard(conn),
            })
        }

        fn get(&self, path: &str) -> Result<Vec<u8>, FetchErr> {
            let verb_w = to_wide("GET");
            let path_w = to_wide(path);
            let req = unsafe {
                WinHttpOpenRequest(
                    self.conn.0,
                    verb_w.as_ptr(),
                    path_w.as_ptr(),
                    null(),
                    null(),
                    null(),
                    WINHTTP_FLAG_SECURE,
                )
            };
            if req.is_null() {
                return Err(FetchErr::Transport(last_err()));
            }
            let _req = HandleGuard(req);

            let sent = unsafe { WinHttpSendRequest(req, null(), 0, null(), 0, 0, 0) };
            if sent == 0 {
                return Err(FetchErr::Transport(last_err()));
            }
            let recvd = unsafe { WinHttpReceiveResponse(req, null_mut()) };
            if recvd == 0 {
                return Err(FetchErr::Transport(last_err()));
            }

            let mut status: u32 = 0;
            let mut status_len = std::mem::size_of::<u32>() as u32;
            let ok_status = unsafe {
                WinHttpQueryHeaders(
                    req,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    null(),
                    (&raw mut status).cast(),
                    &raw mut status_len,
                    null_mut(),
                )
            };
            if ok_status == 0 {
                return Err(FetchErr::Transport(last_err()));
            }
            if status != 200 {
                return Err(FetchErr::HttpStatus(status));
            }

            let mut body = Vec::new();
            let mut chunk = [0_u8; 16 * 1024];
            loop {
                let mut read_len: u32 = 0;
                let ok = unsafe {
                    WinHttpReadData(
                        req,
                        chunk.as_mut_ptr().cast(),
                        chunk.len() as u32,
                        &raw mut read_len,
                    )
                };
                if ok == 0 {
                    return Err(FetchErr::Transport(last_err()));
                }
                if read_len == 0 {
                    break;
                }
                let n = read_len as usize;
                if body.len().saturating_add(n) > MAX_READ_BYTES {
                    return Err(FetchErr::HttpStatus(413));
                }
                body.extend_from_slice(&chunk[..n]);
            }
            Ok(body)
        }
    }

    pub struct WinHttpPoolClient {
        host: &'static str,
        conn: Option<KeepAliveConn>,
    }

    impl WinHttpPoolClient {
        pub fn new(host: &'static str) -> Self {
            Self { host, conn: None }
        }

        pub fn fetch_https_bytes(&mut self, path: &str) -> Result<Vec<u8>, super::FetchFailKind> {
            for attempt in 0..2 {
                if self.conn.is_none() {
                    self.conn = match KeepAliveConn::connect(self.host) {
                        Ok(c) => Some(c),
                        Err(_) => return Err(super::FetchFailKind::Network),
                    };
                }
                if let Some(ref conn) = self.conn {
                    match conn.get(path) {
                        Ok(bytes) => return Ok(bytes),
                        Err(FetchErr::HttpStatus(404 | 410)) => {
                            return Err(super::FetchFailKind::NotFound);
                        }
                        Err(FetchErr::HttpStatus(_)) => {
                            return Err(super::FetchFailKind::Network);
                        }
                        Err(FetchErr::Transport(_)) => {
                            self.conn = None;
                            if attempt == 1 {
                                return Err(super::FetchFailKind::Network);
                            }
                        }
                    }
                }
            }
            Err(super::FetchFailKind::Network)
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn last_err() -> u32 {
        std::io::Error::last_os_error()
            .raw_os_error()
            .and_then(|e| u32::try_from(e).ok())
            .unwrap_or(1)
    }
}

#[cfg(windows)]
use winhttp_pool::WinHttpPoolClient;

#[cfg(not(windows))]
struct WinHttpPoolClient;

#[cfg(not(windows))]
impl WinHttpPoolClient {
    fn new(_host: &'static str) -> Self {
        Self
    }

    fn fetch_https_bytes(&mut self, _path: &str) -> Result<Vec<u8>, FetchFailKind> {
        Err(FetchFailKind::Network)
    }
}

fn enforce_disk_cache_cap(dir: &Path, max_bytes: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let len = meta.len();
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        total = total.saturating_add(len);
        files.push((entry.path(), len, mtime));
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(_, _, t)| *t);
    for (path, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

fn evict_lru(map: &mut HashMap<String, CachedTex>, max: usize) {
    while map.len() > max {
        let oldest = map
            .iter()
            .min_by_key(|(_, v)| v.last_used)
            .map(|(k, _)| k.clone());
        match oldest {
            Some(key) => {
                map.remove(&key);
            }
            None => break,
        }
    }
}

fn clamp_tooltip_pos(ctx: &egui::Context, anchor: Rect, total_w: f32, total_h: f32) -> (f32, f32) {
    let bounds = ctx.content_rect().shrink(8.0);
    let mut x = anchor.right() + 12.0;
    if x + total_w > bounds.right() {
        x = anchor.left() - total_w - 12.0;
    }
    x = x.clamp(bounds.left(), (bounds.right() - total_w).max(bounds.left()));
    let y = (anchor.center().y - total_h * 0.48)
        .clamp(bounds.top(), (bounds.bottom() - total_h).max(bounds.top()));
    (x, y)
}

fn fit_contain(bounds: Rect, aspect: f32) -> Rect {
    let cur = bounds.width() / bounds.height().max(1.0);
    let size = if cur > aspect {
        Vec2::new(bounds.height() * aspect, bounds.height())
    } else {
        Vec2::new(bounds.width(), bounds.width() / aspect)
    };
    Rect::from_center_size(bounds.center(), size)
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

fn pretty_keyword(kw: &str) -> String {
    let up = kw.trim().to_ascii_uppercase();
    match up.as_str() {
        "CLEAVE" => tr(current_lang(), "Cleave", "Удар по соседям").to_owned(),
        "RALLY"
        | "BACON_RALLY"
        | "TAUNT"
        | "DIVINE_SHIELD"
        | "POISONOUS"
        | "VENOMOUS"
        | "WINDFURY"
        | "REBORN"
        | "DEATHRATTLE"
        | "BATTLECRY"
        | "MAGNETIC"
        | "AVENGE"
        | "STEALTH"
        | "RESILIENT"
        | "MISSION"
        | "ACTIVATE"
        | "ELEMENTAL_INVOCATION" => keyword_label(&up, current_lang()).to_owned(),
        other => other.to_owned(),
    }
}

pub(crate) fn classify_trinket_tint(
    card_id: &str,
    idx: usize,
    cards: &[bg_card_db::Card],
) -> Color32 {
    let card = find_card(cards, card_id);
    let kind = card.map_or("", |c| c.kind.as_str());
    if kind.eq_ignore_ascii_case("BATTLEGROUND_TRINKET") || card_id.contains("MagicItem") {
        let is_greater = card.and_then(|c| c.cost).is_some_and(|cost| cost >= 4) || idx > 0;
        if is_greater {
            Color32::WHITE
        } else {
            Color32::from_rgb(220, 226, 238)
        }
    } else {
        Color32::from_rgb(224, 198, 255)
    }
}

pub(crate) fn modifier_coin_cost_for_card(
    card: Option<&bg_card_db::Card>,
    card_id: &str,
) -> Option<u8> {
    let is_trinket = card.is_some_and(|c| c.kind.eq_ignore_ascii_case("BATTLEGROUND_TRINKET"))
        || card_id.contains("MagicItem");
    if is_trinket {
        card.and_then(|c| c.cost)
    } else {
        None
    }
}

pub(crate) fn hero_power_coin_cost_for_card(
    card: Option<&bg_card_db::Card>,
    raw_text: Option<&str>,
) -> Option<u8> {
    let card = card?;
    let cost = card.cost?;
    if cost > 0 {
        return Some(cost);
    }
    let has_passive_mechanic = card.mechanics.iter().any(|m| {
        matches!(
            m.to_ascii_uppercase().as_str(),
            "PASSIVE" | "AURA" | "TRIGGER_VISUAL" | "START_OF_COMBAT" | "AVENGE"
        )
    });
    if has_passive_mechanic {
        return None;
    }
    if let Some(text) = raw_text {
        let cleaned = text
            .replace("[x]", "")
            .replace("<b>", "")
            .replace("</b>", "")
            .replace("<i>", "")
            .replace("</i>", "")
            .replace('\n', " ")
            .trim()
            .to_ascii_lowercase();
        if [
            "passive",
            "start the game",
            "at the start of",
            "at the end of",
            "after ",
            "whenever ",
            "on turn ",
            "minions ",
            "the first minion",
            "you only need",
            "darkmoon tickets",
        ]
        .iter()
        .any(|prefix| cleaned.starts_with(prefix))
        {
            return None;
        }
    }
    Some(0)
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
    for &(ox, oy) in OUTLINE_8 {
        painter.galley(
            origin + Vec2::new(ox * stroke_r, oy * stroke_r),
            galley.clone(),
            Color32::BLACK,
        );
    }
    painter.galley(origin, galley, fg);
}

const HS_BUFF_GREEN: Color32 = Color32::from_rgb(0x22, 0xF0, 0x22);
const HS_DEBUFF_RED: Color32 = Color32::from_rgb(0xFF, 0x3A, 0x3A);

fn hs_card_stat_font_size(card_w: f32, text: &str) -> f32 {
    match text.len() {
        0..=1 => card_w * 0.212,
        2 => card_w * 0.166,
        3 => card_w * 0.126,
        _ => card_w * 0.104,
    }
}

fn hs_card_stat_stroke(text: &str) -> f32 {
    if text.len() <= 2 { 2.0 } else { 1.65 }
}

fn hs_card_stat_color(live: i32, base: Option<i32>) -> Color32 {
    match base {
        Some(b) if live > b => HS_BUFF_GREEN,
        Some(b) if live < b => HS_DEBUFF_RED,
        _ => Color32::WHITE,
    }
}

pub fn pretty_race(race: &str) -> String {
    race_label(race, current_lang())
}

pub fn attach_card_link_context_menu(
    resp: &egui::Response,
    card_id: &str,
    golden: bool,
    assets: &SharedAssets,
) {
    if card_id.is_empty() {
        return;
    }
    let blizz_url = assets.card_blizzard_url(card_id);
    let img_url = assets.card_render_url(card_id, golden);
    let lang = assets.current_lang();
    resp.context_menu(|ui| {
        ui.set_min_width(185.0);
        if let Some(url) = blizz_url.as_ref() {
            if ui
                .button(tr(lang, "Open on Blizzard ↗", "Открыть на Blizzard ↗"))
                .clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url.clone()));
                ui.close();
            }
            if ui
                .button(tr(lang, "Copy card link", "Копировать ссылку на карту"))
                .clicked()
            {
                ui.ctx().copy_text(url.clone());
                ui.close();
            }
        }
        if ui
            .button(tr(
                lang,
                "Copy card image URL",
                "Копировать ссылку на изображение",
            ))
            .clicked()
        {
            ui.ctx().copy_text(img_url.clone());
            ui.close();
        }
    });
}

pub fn clean_hs_card_text(raw: &str) -> String {
    let had_x = raw.contains("[x]");
    let stripped = raw
        .replace("[x]", "")
        .replace("<i>", "")
        .replace("</i>", "")
        .replace(['$', '#', '_'], "")
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    if had_x {
        stripped.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        stripped
            .lines()
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

const BOLD_PHRASES: &[&str] = &[
    "Start of Combat:",
    "Battlecry:",
    "Spellcraft:",
    "Deathrattle:",
    "Divine Shield",
    "Windfury",
    "Poisonous",
    "Venomous",
    "Magnetize",
    "Avenge",
    "Taunt",
    "Reborn",
    "Cleave",
    "Rally:",
    "Rally",
];

fn append_keyword_highlights(
    job: &mut egui::text::LayoutJob,
    segment: &str,
    size: f32,
    color: Color32,
) {
    let mut rem = segment;
    while !rem.is_empty() {
        let earliest = BOLD_PHRASES
            .iter()
            .filter_map(|&kw| rem.find(kw).map(|pos| (pos, kw)))
            .min_by_key(|&(pos, kw)| (pos, std::cmp::Reverse(kw.len())));
        match earliest {
            Some((0, kw)) => {
                job.append(
                    kw,
                    0.0,
                    egui::TextFormat::simple(hs_rules_bold(size), color),
                );
                rem = &rem[kw.len()..];
            }
            Some((pos, _)) => {
                job.append(
                    &rem[..pos],
                    0.0,
                    egui::TextFormat::simple(hs_rules(size), color),
                );
                rem = &rem[pos..];
            }
            None => {
                job.append(rem, 0.0, egui::TextFormat::simple(hs_rules(size), color));
                break;
            }
        }
    }
}

fn build_rules_layout_job(
    text: &str,
    max_width: f32,
    size: f32,
    color: Color32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = max_width.max(40.0);
    job.halign = egui::Align::Center;
    let has_explicit_bold = text.contains("<b>");
    let mut rem = text;
    let mut bold_depth: usize = 0;
    while !rem.is_empty() {
        let next_open = rem.find("<b>");
        let next_close = rem.find("</b>");
        let earliest = match (next_open, next_close) {
            (Some(o), Some(c)) => {
                if o <= c {
                    Some((o, true))
                } else {
                    Some((c, false))
                }
            }
            (Some(o), None) => Some((o, true)),
            (None, Some(c)) => Some((c, false)),
            (None, None) => None,
        };
        match earliest {
            Some((pos, is_open)) => {
                if pos > 0 {
                    let seg = &rem[..pos];
                    if bold_depth > 0 {
                        job.append(
                            seg,
                            0.0,
                            egui::TextFormat::simple(hs_rules_bold(size), color),
                        );
                    } else if has_explicit_bold {
                        job.append(seg, 0.0, egui::TextFormat::simple(hs_rules(size), color));
                    } else {
                        append_keyword_highlights(&mut job, seg, size, color);
                    }
                }
                if is_open {
                    bold_depth += 1;
                    rem = &rem[pos + 3..];
                } else {
                    bold_depth = bold_depth.saturating_sub(1);
                    rem = &rem[pos + 4..];
                }
            }
            None => {
                if bold_depth > 0 {
                    job.append(
                        rem,
                        0.0,
                        egui::TextFormat::simple(hs_rules_bold(size), color),
                    );
                } else if has_explicit_bold {
                    job.append(rem, 0.0, egui::TextFormat::simple(hs_rules(size), color));
                } else {
                    append_keyword_highlights(&mut job, rem, size, color);
                }
                break;
            }
        }
    }
    job
}

fn ribbon_wave_y_and_angle(u: f32, banner_w: f32, banner_h: f32) -> (f32, f32) {
    let phase = (u - 0.36) * 4.55;
    let y_frac = 0.480 - 0.152 * phase.sin();
    let dy_du = -0.152 * 4.55 * phase.cos();
    let angle = ((dy_du * banner_h) / banner_w.max(1.0))
        .atan()
        .clamp(-0.24, 0.20);
    (y_frac, angle)
}

fn paint_curved_card_name(painter: &egui::Painter, banner: Rect, name: &str) {
    let w = banner.width();
    let base_size = (w * 0.086).clamp(11.5, 18.5);
    let chars: Vec<char> = name.chars().collect();
    if chars.is_empty() {
        return;
    }
    let raw_font = hs_title(base_size);
    let raw_total_w: f32 = chars
        .iter()
        .map(|&ch| {
            painter
                .layout_no_wrap(ch.to_string(), raw_font.clone(), Color32::WHITE)
                .size()
                .x
                * 0.93
        })
        .sum();
    let font_size = if raw_total_w > w * 0.78 {
        (base_size * (w * 0.78 / raw_total_w)).max(10.0)
    } else {
        base_size
    };
    let font = hs_title(font_size);
    let advances: Vec<f32> = chars
        .iter()
        .map(|&ch| {
            let g = painter.layout_no_wrap(ch.to_string(), font.clone(), Color32::WHITE);
            g.size().x * 0.93
        })
        .collect();
    let total_w: f32 = advances.iter().sum();
    let stroke_r = (font_size * 0.085).clamp(1.0, 1.55);
    let mut cursor = banner.center().x - total_w * 0.5;
    for (ch, adv) in chars.into_iter().zip(advances) {
        let cx = cursor + adv * 0.5;
        let u = ((cx - banner.left()) / w.max(1.0)).clamp(0.08, 0.92);
        let (y_frac, angle) = ribbon_wave_y_and_angle(u, w, banner.height());
        let pos = Pos2::new(cx, banner.top() + banner.height() * y_frac);
        let g = painter.layout_no_wrap(ch.to_string(), font.clone(), Color32::PLACEHOLDER);
        let (sin_a, cos_a) = angle.sin_cos();
        let hx = g.size().x * 0.5;
        let hy = g.size().y * 0.5;
        let origin = Pos2::new(
            pos.x - (hx * cos_a - hy * sin_a),
            pos.y - (hx * sin_a + hy * cos_a),
        );
        for &(ox, oy) in OUTLINE_8 {
            let mut ts = TextShape::new(
                origin + Vec2::new(ox * stroke_r, oy * stroke_r),
                g.clone(),
                Color32::BLACK,
            );
            ts.angle = angle;
            painter.add(Shape::Text(ts));
        }
        let mut fg = TextShape::new(origin, g, Color32::WHITE);
        fg.angle = angle;
        painter.add(Shape::Text(fg));
        cursor += adv;
    }
}

fn paint_fitted_rules(painter: &egui::Painter, rect: Rect, text: &str, color: Color32) {
    let mut size = (rect.width() * 0.086).clamp(11.5, 14.8);
    let galley = loop {
        let job = build_rules_layout_job(text, rect.width(), size, color);
        let g = painter.layout_job(job);
        if g.size().y <= rect.height() || size <= 9.0 {
            break g;
        }
        size -= 0.5;
    };
    let pos = Pos2::new(rect.center().x, rect.center().y - galley.size().y * 0.5);
    painter.galley(pos, galley, color);
}

fn paint_build_strip(painter: &egui::Painter, rect: Rect, build: u32) {
    paint_note_strip(
        painter,
        rect,
        &format!("recorded build · {build}"),
        ACCENT_CORAL,
    );
}

fn paint_note_strip(painter: &egui::Painter, rect: Rect, text: &str, color: Color32) {
    painter.rect(
        rect,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(0, 0, 0, 240),
        Stroke::new(1.0, Color32::from_rgb(0x2A, 0x2A, 0x2A)),
        StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        mono(9.5),
        color,
    );
}

impl SharedAssets {
    fn show_historical_card_tooltip(
        &mut self,
        ctx: &egui::Context,
        anchor: Rect,
        card_id: &str,
        hist: &HistoricalCardSnapshot,
        live_minion: Option<&Minion>,
    ) {
        let pal = Palette::of(ctx);
        let golden = live_minion.is_some_and(|m| m.golden == Some(true)) || card_id.ends_with("_G");
        let tile_tex = self
            .square_tile_tex(card_id)
            .or_else(|| self.overlay.square_tile(card_id))
            .or_else(|| self.portrait_art(card_id, hist.name));

        let card_w = 296.0_f32;
        let pad_x = 14.0_f32;
        let pad_y = 12.0_f32;
        let text_w = (card_w - pad_x * 2.0 - 4.0).max(120.0);

        let rules_raw = if !hist.rules.is_empty() {
            hist.rules.to_owned()
        } else {
            self.lookup_rules_text(card_id, golden).unwrap_or_default()
        };
        let rules_clean = strip_tooltip_markup(&rules_raw);

        let mut meta_parts: Vec<String> = Vec::new();
        if let Some(t) = hist.tier {
            meta_parts.push(format!("Tier {t}"));
        }
        if let Some(c) = hist.cost {
            meta_parts.push(format!("Cost {c}g"));
        }
        if let (Some(a), Some(h)) = (hist.atk, hist.hp) {
            let scale = if golden { 2 } else { 1 };
            meta_parts.push(format!(
                "Base {}/{}",
                a.saturating_mul(scale),
                h.saturating_mul(scale)
            ));
        }
        if let Some(tr) = hist.tribe {
            meta_parts.push(tr.to_owned());
        }
        let meta_line = meta_parts.join(" · ");

        let live_line = live_minion.and_then(|m| {
            let (a, h) = (m.attack?, m.health?);
            let same_as_base = hist.atk.zip(hist.hp).is_some_and(|(ba, bh)| {
                let scale = if golden { 2 } else { 1 };
                a == ba.saturating_mul(scale) && h == bh.saturating_mul(scale)
            });
            (!same_as_base).then(|| format!("In this match: {a}/{h}"))
        });

        let tag_label = if hist.removed_in_patch {
            "REMOVED IN 36.6.3"
        } else {
            "PRE-36.6.3"
        };
        let accent = hist.change_kind.color(pal);

        // Pre-measure heights using ctx fonts so tooltip clamping never overflows or clips.
        let rules_galley = (!rules_clean.is_empty()).then(|| {
            ctx.fonts_mut(|f| f.layout(rules_clean.clone(), sans(12.0), pal.text_primary, text_w))
        });
        let footer_galley =
            ctx.fonts_mut(|f| f.layout(hist.change_summary.clone(), mono(10.5), accent, text_w));

        let header_h = 50.0_f32;
        let live_h = if live_line.is_some() { 18.0 } else { 0.0 };
        let rules_h = rules_galley.as_ref().map_or(0.0, |g| g.size().y + 10.0);
        let footer_h = footer_galley.size().y + 16.0;
        let total_h = pad_y * 2.0 + header_h + live_h + rules_h + footer_h;

        let bounds = ctx.content_rect().shrink(8.0);
        let (x, y) = clamp_tooltip_pos(ctx, anchor, card_w, total_h);

        egui::Area::new(Id::new("cinder_historical_card_tooltip"))
            .order(Order::Tooltip)
            .interactable(false)
            .fixed_pos(Pos2::new(x, y))
            .constrain_to(bounds)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 20,
                        spread: 2,
                        color: Color32::from_black_alpha(190),
                    })
                    .show(ui, |ui| {
                        let (outer, _) =
                            ui.allocate_exact_size(Vec2::new(card_w, total_h), Sense::hover());
                        let p = ui.painter();
                        p.rect(
                            outer,
                            CornerRadius::ZERO,
                            pal.surface,
                            Stroke::new(1.0, pal.hairline),
                            StrokeKind::Inside,
                        );
                        p.rect_filled(
                            Rect::from_min_size(outer.min, Vec2::new(2.0, outer.height())),
                            CornerRadius::ZERO,
                            accent,
                        );

                        let inner_l = outer.left() + pad_x;
                        let inner_r = outer.right() - pad_x;
                        let mut cur_y = outer.top() + pad_y;

                        // Portrait + title + historical badge
                        let art_sz = 44.0_f32;
                        let art_rect =
                            Rect::from_min_size(Pos2::new(inner_l, cur_y), Vec2::splat(art_sz));
                        p.rect_filled(art_rect, CornerRadius::ZERO, pal.bg);
                        if let Some(tex) = tile_tex {
                            p.image(
                                tex,
                                art_rect.shrink(1.0),
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                        p.rect_stroke(
                            art_rect,
                            CornerRadius::ZERO,
                            Stroke::new(1.0, pal.hairline),
                            StrokeKind::Inside,
                        );

                        let title_x = art_rect.right() + 10.0;
                        let pill_g =
                            p.layout_no_wrap(tag_label.to_owned(), mono(9.0), pal.accent_coral);
                        let pill_w = pill_g.size().x + 8.0;
                        let pill_rect = Rect::from_min_size(
                            Pos2::new(inner_r - pill_w, cur_y + 1.0),
                            Vec2::new(pill_w, 16.0),
                        );
                        p.rect(
                            pill_rect,
                            CornerRadius::ZERO,
                            pal.coral_fill,
                            Stroke::new(1.0, pal.accent_coral),
                            StrokeKind::Inside,
                        );
                        p.galley(
                            Pos2::new(
                                pill_rect.left() + 4.0,
                                pill_rect.center().y - pill_g.size().y * 0.5,
                            ),
                            pill_g,
                            pal.accent_coral,
                        );

                        let name_max_w = (pill_rect.left() - title_x - 6.0).max(80.0);
                        let name_g = p.layout(
                            hist.name.to_owned(),
                            sans_bold(13.5),
                            pal.text_primary,
                            name_max_w,
                        );
                        p.galley(Pos2::new(title_x, cur_y), name_g, pal.text_primary);

                        if !meta_line.is_empty() {
                            p.text(
                                Pos2::new(title_x, cur_y + 24.0),
                                Align2::LEFT_TOP,
                                meta_line,
                                mono(10.5),
                                pal.text_secondary,
                            );
                        }

                        cur_y += header_h;

                        if let Some(live) = live_line {
                            p.text(
                                Pos2::new(inner_l, cur_y),
                                Align2::LEFT_TOP,
                                live,
                                mono(10.5),
                                pal.hero_win,
                            );
                            cur_y += live_h;
                        }

                        if let Some(g) = rules_galley {
                            let h = g.size().y;
                            p.galley(Pos2::new(inner_l, cur_y), g, pal.text_primary);
                            cur_y += h + 10.0;
                        }

                        let sep_y = cur_y.floor() + 0.5;
                        p.line_segment(
                            [Pos2::new(inner_l, sep_y), Pos2::new(inner_r, sep_y)],
                            Stroke::new(1.0, pal.row_hairline),
                        );
                        p.galley(Pos2::new(inner_l, cur_y + 7.0), footer_galley, accent);
                    });
            });
    }
}

fn strip_tooltip_markup(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            '\n' if !in_tag => out.push(' '),
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("[x]", "").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_skin_suffix_handles_skin_and_regular_ids() {
        assert_eq!(strip_skin_suffix("BG26_HERO_104_SKIN_A"), "BG26_HERO_104");
        assert_eq!(
            strip_skin_suffix("TB_BaconShop_HERO_59_SKIN_G"),
            "TB_BaconShop_HERO_59"
        );
        assert_eq!(strip_skin_suffix("BG31_HERO_005_SKIN_A"), "BG31_HERO_005");
        assert_eq!(strip_skin_suffix("BG36_360"), "BG36_360");
        assert_eq!(canonical_art_key("BG26_HERO_104_SKIN_A_G"), "BG26_HERO_104");
    }

    #[test]
    fn resolves_bg36_portraits_from_overlay_index() {
        let assets_dir = resolve_assets_dir().expect("bg-overlay-ui/assets dir should resolve");
        let overlay_portraits: HashMap<String, [u64; 2]> =
            read_json_index(&assets_dir.join("overlay/portraits.json"))
                .expect("overlay/portraits.json should parse");
        assert!(overlay_portraits.contains_key("BG36_360"));
        assert!(overlay_portraits.contains_key("BG36_200"));
        assert!(overlay_portraits.contains_key("BG36_110"));
    }

    #[test]
    fn first_asset_requests_resolve_after_worker_loads_indexes() {
        let ctx = egui::Context::default();
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let minion_id = "BG19_010";
        let tile_id = "BG36_MagicItem_200";
        assert_eq!(assets.card_name(minion_id), minion_id);
        assert!(assets.enqueue_portrait_art(minion_id, "Sewer Rat", 1));
        assert!(assets.enqueue_square_tile(tile_id, 1));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !assets.portrait_pending.is_empty() || !assets.tile_pending.is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "startup asset requests did not finish"
            );
            assets.poll(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(assets.card_name(minion_id), "Sewer Rat");
        assert!(
            assets.portraits[&canonical_art_key(minion_id)]
                .texture
                .is_some()
        );
        assert!(
            assets.square_tiles[&canonical_art_key(tile_id)]
                .texture
                .is_some()
        );
    }

    #[test]
    fn candidate_card_ids_with_catalog_resolves_golden_normal_dbf_id() {
        let cards = Arc::new(vec![
            bg_card_db::Card {
                id: "BG_LOE_077".to_owned(),
                dbf_id: 1001,
                name: "Khadgar".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(3),
                attack: Some(2),
                health: Some(2),
                cost: None,
                pool_minion: true,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: Some(1002),
                races: Vec::new(),
                mechanics: Vec::new(),
            },
            bg_card_db::Card {
                id: "TB_BaconUps_109".to_owned(),
                dbf_id: 1002,
                name: "Khadgar".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(3),
                attack: Some(4),
                health: Some(4),
                cost: None,
                pool_minion: false,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: Some(1001),
                golden_dbf_id: None,
                races: Vec::new(),
                mechanics: Vec::new(),
            },
        ]);
        let assets = SharedAssets::new(egui::Context::default(), cards, Arc::new(HashMap::new()));
        let cands = assets.candidate_card_ids_with_catalog("TB_BaconUps_109");
        assert!(cands.iter().any(|id| id == "TB_BaconUps_109"));
        assert!(cands.iter().any(|id| id == "BG_LOE_077"));
    }

    #[test]
    fn alpha_trim_rgba_crops_transparent_margins() {
        let mut img = RgbaImage::from_pixel(20, 30, image::Rgba([0, 0, 0, 0]));
        for y in 6..18 {
            for x in 4..14 {
                img.put_pixel(x, y, image::Rgba([255, 200, 100, 255]));
            }
        }
        let trimmed = alpha_trim_rgba(&img);
        assert_eq!(trimmed.dimensions(), (10, 12));
    }

    #[test]
    fn clean_hs_card_text_and_pretty_race_format_cleanly() {
        assert_eq!(
            clean_hs_card_text("[x]<b>Battlecry:</b>\nGive a $Dragon <i>+2/+2</i>."),
            "<b>Battlecry:</b> Give a Dragon +2/+2."
        );
        assert_eq!(pretty_race("DRAGON"), "Dragon");
        assert_eq!(pretty_race("MECHANICAL"), "Mech");
        assert_eq!(pretty_race("QUILBOAR"), "Quilboar");
    }

    #[test]
    fn describe_card_resolves_golden_rules_and_pretty_race() {
        let cards = Arc::new(vec![
            bg_card_db::Card {
                id: "BGS_041".to_owned(),
                dbf_id: 2001,
                name: "Kalecgos, Arcane Aspect".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(6),
                attack: Some(4),
                health: Some(12),
                cost: None,
                pool_minion: true,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: Some(2002),
                races: vec!["DRAGON".to_owned()],
                mechanics: Vec::new(),
            },
            bg_card_db::Card {
                id: "TB_BaconUps_109".to_owned(),
                dbf_id: 2002,
                name: "Kalecgos, Arcane Aspect".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(6),
                attack: Some(8),
                health: Some(24),
                cost: None,
                pool_minion: false,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: Some(2001),
                golden_dbf_id: None,
                races: vec!["DRAGON".to_owned()],
                mechanics: Vec::new(),
            },
        ]);
        let mut texts = HashMap::new();
        texts.insert(
            "BGS_041".to_owned(),
            "After you trigger a <b>Battlecry</b>, give your Dragons +1/+1.".to_owned(),
        );
        texts.insert(
            "TB_BaconUps_109".to_owned(),
            "[x]After you trigger a <b>Battlecry</b>,\ngive your Dragons +2/+2.".to_owned(),
        );
        let assets = SharedAssets::new(egui::Context::default(), cards, Arc::new(texts));
        let golden_minion = Minion {
            entity_id: 1,
            card_id: Some("BGS_041".to_owned()),
            position: 1,
            attack: Some(8),
            health: Some(24),
            keywords: Vec::new(),
            golden: Some(true),
            tavern_tier: Some(6),
            enchantments: Vec::new(),
        };
        let (tier, tribe, rules) = assets.describe_card("BGS_041", &golden_minion);
        assert_eq!(tier, Some(6));
        assert_eq!(tribe.as_deref(), Some("Dragon"));
        assert_eq!(
            rules,
            "After you trigger a <b>Battlecry</b>, give your Dragons +2/+2."
        );
    }

    #[test]
    fn trim_white_pillarbox_strips_side_bars_and_preserves_artwork() {
        let mut rgb = image::RgbImage::from_pixel(256, 256, image::Rgb([40, 110, 180]));
        for y in 0..256 {
            for x in 0..34 {
                rgb.put_pixel(x, y, image::Rgb([255, 255, 255]));
            }
            for x in 222..256 {
                rgb.put_pixel(x, y, image::Rgb([255, 255, 255]));
            }
        }
        let img = image::DynamicImage::ImageRgb8(rgb);
        let trimmed = trim_white_pillarbox(&img);
        assert_eq!(trimmed.width(), 256 - 34 * 2 - 4);
        assert_eq!(trimmed.height(), 256);

        let clean = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            256,
            256,
            image::Rgb([80, 130, 90]),
        ));
        let untouched = trim_white_pillarbox(&clean);
        assert_eq!((untouched.width(), untouched.height()), (256, 256));
    }

    #[test]
    fn clamp_tooltip_pos_keeps_bottom_edge_cards_inside_screen() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..Default::default()
        };
        let anchor = Rect::from_min_size(Pos2::new(1180.0, 650.0), Vec2::new(64.0, 64.0));
        let total_w = 284.0;
        let total_h = 410.0;
        let mut pos = (0.0_f32, 0.0_f32);
        let _ = ctx.run(input, |ctx| {
            pos = clamp_tooltip_pos(ctx, anchor, total_w, total_h);
        });
        assert!(pos.0 >= 8.0);
        assert!(pos.0 + total_w <= 1272.0);
        assert!(pos.1 >= 8.0);
        assert!(pos.1 + total_h <= 712.0);
    }

    #[test]
    fn nested_bold_tags_emit_clean_text_without_raw_tags() {
        let job = build_rules_layout_job(
            "<b><b>Bonus Keyword</b>s</b> and <b><b>Windfury</b>.</b>",
            180.0,
            13.0,
            Color32::WHITE,
        );
        assert_eq!(job.text, "Bonus Keywords and Windfury.");
        assert!(!job.text.contains("<b>"));
        assert!(!job.text.contains("</b>"));
    }

    #[test]
    fn hs_card_stat_color_and_size_match_buffed_and_base_rules() {
        assert_eq!(hs_card_stat_color(5, Some(3)), HS_BUFF_GREEN);
        assert_eq!(hs_card_stat_color(2, Some(7)), HS_DEBUFF_RED);
        assert_eq!(hs_card_stat_color(3, Some(3)), Color32::WHITE);
        assert_eq!(hs_card_stat_color(8, None), Color32::WHITE);

        let w = 240.0_f32;
        assert!((hs_card_stat_font_size(w, "3") - w * 0.212).abs() < 1e-4);
        assert!((hs_card_stat_font_size(w, "12") - w * 0.166).abs() < 1e-4);
        assert!((hs_card_stat_font_size(w, "120") - w * 0.126).abs() < 1e-4);
        assert!((hs_card_stat_font_size(w, "1.2k") - w * 0.104).abs() < 1e-4);
        assert!((hs_card_stat_stroke("3") - 2.0).abs() < 1e-4);
        assert!((hs_card_stat_stroke("12") - 2.0).abs() < 1e-4);
        assert!((hs_card_stat_stroke("120") - 1.65).abs() < 1e-4);

        let cards = Arc::new(vec![
            bg_card_db::Card {
                id: "BG_TEST_01".to_owned(),
                dbf_id: 3001,
                name: "Hot-Air Surveyor".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(2),
                attack: Some(3),
                health: Some(7),
                cost: None,
                pool_minion: true,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: Some(3002),
                races: Vec::new(),
                mechanics: Vec::new(),
            },
            bg_card_db::Card {
                id: "TB_BaconUps_999".to_owned(),
                dbf_id: 3002,
                name: "Hot-Air Surveyor".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(2),
                attack: Some(6),
                health: Some(14),
                cost: None,
                pool_minion: false,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: Some(3001),
                golden_dbf_id: None,
                races: Vec::new(),
                mechanics: Vec::new(),
            },
            bg_card_db::Card {
                id: "BG_TEST_02".to_owned(),
                dbf_id: 3003,
                name: "Fallback Minion".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(1),
                attack: Some(2),
                health: Some(5),
                cost: None,
                pool_minion: true,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: None,
                races: Vec::new(),
                mechanics: Vec::new(),
            },
        ]);
        let assets = SharedAssets::new(egui::Context::default(), cards, Arc::new(HashMap::new()));
        assert_eq!(
            assets.base_stats_for_minion("BG_TEST_01", false),
            (Some(3), Some(7))
        );
        assert_eq!(
            assets.base_stats_for_minion("BG_TEST_01", true),
            (Some(6), Some(14))
        );
        assert_eq!(
            assets.base_stats_for_minion("TB_BaconUps_999", true),
            (Some(6), Some(14))
        );
        assert_eq!(
            assets.base_stats_for_minion("BG_TEST_02", true),
            (Some(4), Some(10))
        );
    }

    #[test]
    fn golden_composite_dimensions_match_unity_card_body() {
        let golden_w = GOLDEN_CARD_W;
        let golden_h = golden_w * GOLDEN_CARD_ASPECT;
        let unity_body_w = 240.0_f32;
        let unity_body_h = 362.8_f32;
        assert!(
            (golden_w - unity_body_w).abs() <= 6.0,
            "Golden body width {golden_w} should match Unity body width {unity_body_w}"
        );
        assert!(
            (golden_h - unity_body_h).abs() <= 6.0,
            "Golden body height {golden_h} should match Unity body height {unity_body_h}"
        );

        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(golden_w, golden_h));
        let rules_y_frac = 0.664_f32;
        assert!(rules_y_frac > 0.640);
        let rules_with_tribe = relative(rect, 0.135, rules_y_frac, 0.73, 0.214);
        assert!(rules_with_tribe.bottom() <= golden_h * 0.894);
    }

    #[test]
    fn ribbon_wave_tracks_name_premium_centerline() {
        let banner_w = GOLDEN_CARD_W * 0.94;
        let banner_h = GOLDEN_CARD_W * GOLDEN_CARD_ASPECT * 0.150;
        let (y_left, _) = ribbon_wave_y_and_angle(0.20, banner_w, banner_h);
        let (y_mid, _) = ribbon_wave_y_and_angle(0.50, banner_w, banner_h);
        let (y_crest, angle_crest) = ribbon_wave_y_and_angle(0.70, banner_w, banner_h);
        let (_, angle_climb) = ribbon_wave_y_and_angle(0.36, banner_w, banner_h);

        assert!((y_left - 0.58).abs() < 0.03, "y_left={y_left}");
        assert!((y_mid - 0.39).abs() < 0.03, "y_mid={y_mid}");
        assert!((y_crest - 0.33).abs() < 0.02, "y_crest={y_crest}");
        assert!(angle_crest.abs() < 0.03, "angle_crest={angle_crest}");
        assert!(angle_climb < -0.10, "angle_climb={angle_climb}");
    }

    #[test]
    fn explicit_bold_tags_preserve_colons_and_non_x_line_breaks() {
        let cleaned_non_x = clean_hs_card_text("<b>Rally:</b>\nGet 2 <b>Blood Gems</b>.");
        assert_eq!(cleaned_non_x, "<b>Rally:</b>\nGet 2 <b>Blood Gems</b>.");

        let job = build_rules_layout_job(&cleaned_non_x, 160.0, 14.0, Color32::WHITE);
        assert_eq!(job.text, "Rally:\nGet 2 Blood Gems.");
        assert_eq!(job.sections.len(), 4);
        assert_eq!(
            job.sections[0].format.font_id,
            hs_rules_bold(14.0),
            "<b>Rally:</b> must keep the colon bolded as one section"
        );
        assert_eq!(job.sections[1].format.font_id, hs_rules(14.0));
        assert_eq!(job.sections[2].format.font_id, hs_rules_bold(14.0));
        assert_eq!(job.sections[3].format.font_id, hs_rules(14.0));
    }

    #[test]
    fn art_offline_ignores_not_found_and_enchantments_and_clears_on_recovery() {
        let cards = Arc::new(vec![bg_card_db::Card {
            id: "BG_ENCH_01".to_owned(),
            dbf_id: 9001,
            name: "Dummy Enchantment".to_owned(),
            kind: "ENCHANTMENT".to_owned(),
            tier: None,
            attack: None,
            health: None,
            cost: None,
            pool_minion: false,
            pool_spell: false,
            duos_exclusive: false,
            buddy: false,
            hero_dbf_id: None,
            normal_dbf_id: None,
            golden_dbf_id: None,
            races: Vec::new(),
            mechanics: Vec::new(),
        }]);
        let mut assets =
            SharedAssets::new(egui::Context::default(), cards, Arc::new(HashMap::new()));

        assets.begin_frame();
        assets.mark_visible_key("BG_VISIBLE_1");
        assets.mark_visible_key("BG_ENCH_01");
        assets.mark_visible_key("BG31_808pe");
        assets.begin_frame();

        assets.record_art_outcome(
            "BG_VISIBLE_1",
            false,
            Some(&(
                "https://art.hearthstonejson.com/v1/256x/BG_VISIBLE_1.jpg".to_owned(),
                FetchFailKind::NotFound,
            )),
        );
        assets.record_art_outcome(
            "BG_ENCH_01",
            false,
            Some(&(
                "https://art.hearthstonejson.com/v1/256x/BG_ENCH_01.jpg".to_owned(),
                FetchFailKind::Network,
            )),
        );
        assets.record_art_outcome(
            "BG31_808pe",
            false,
            Some(&(
                "https://art.hearthstonejson.com/v1/256x/BG31_808pe.jpg".to_owned(),
                FetchFailKind::Network,
            )),
        );
        assert_eq!(
            assets.failed_art_count(),
            0,
            "404s and enchantment IDs must not trigger Art offline"
        );

        assets.record_art_outcome(
            "BG_HIDDEN_NETWORK",
            false,
            Some(&(
                "https://art.hearthstonejson.com/v1/256x/BG_HIDDEN_NETWORK.jpg".to_owned(),
                FetchFailKind::Network,
            )),
        );
        assert_eq!(
            assets.failed_art_count(),
            0,
            "non-visible network failure must not trigger Art offline"
        );

        assets.record_art_outcome(
            "BG_VISIBLE_1",
            false,
            Some(&(
                "https://art.hearthstonejson.com/v1/256x/BG_VISIBLE_1.jpg".to_owned(),
                FetchFailKind::Network,
            )),
        );
        assert_eq!(assets.failed_art_count(), 1);

        assets.record_art_outcome("BG_VISIBLE_1", true, None);
        assert_eq!(assets.failed_art_count(), 0);
    }

    #[test]
    fn golden_render_candidates_resolves_modern_and_legacy_triple_ids() {
        let mk_card =
            |id: &str, dbf_id: u32, normal_dbf_id: Option<u32>, golden_dbf_id: Option<u32>| {
                bg_card_db::Card {
                    id: id.to_owned(),
                    dbf_id,
                    name: id.to_owned(),
                    kind: "MINION".to_owned(),
                    tier: Some(5),
                    attack: Some(4),
                    health: Some(4),
                    cost: None,
                    pool_minion: true,
                    pool_spell: false,
                    duos_exclusive: false,
                    buddy: false,
                    hero_dbf_id: None,
                    normal_dbf_id,
                    golden_dbf_id,
                    races: Vec::new(),
                    mechanics: Vec::new(),
                }
            };
        let cards = Arc::new(vec![
            mk_card("BG29_813", 101, None, Some(102)),
            mk_card("BG29_813_G", 102, Some(101), None),
            mk_card("BGS_041", 201, None, Some(202)),
            mk_card("TB_BaconUps_109", 202, Some(201), None),
        ]);
        let assets = SharedAssets::new(egui::Context::default(), cards, Arc::new(HashMap::new()));

        assert_eq!(
            assets.golden_render_candidates("BG29_813"),
            vec!["BG29_813_G_triple".to_owned()]
        );
        assert_eq!(
            assets.golden_render_candidates("BG29_813_G"),
            vec!["BG29_813_G_triple".to_owned()]
        );
        assert_eq!(
            assets.golden_render_candidates("BGS_041"),
            vec![
                "TB_BaconUps_109_triple".to_owned(),
                "BGS_041_G_triple".to_owned(),
            ]
        );
        assert_eq!(
            assets
                .golden_render_candidates("TB_BaconUps_109")
                .first()
                .map(String::as_str),
            Some("TB_BaconUps_109_triple")
        );
        assert_eq!(SharedAssets::unity_art_key("BG29_813", false), "BG29_813");
        assert_eq!(
            SharedAssets::unity_art_key("BG29_813", true),
            "BG29_813_triple"
        );
        assert_eq!(
            SharedAssets::unity_art_key("BG29_813_G", true),
            "BG29_813_triple"
        );
    }

    #[test]
    fn render_url_paths_uses_bgs_triple_only_for_golden_candidates() {
        assert_eq!(
            render_url_paths("BG29_813_G_triple"),
            vec!["/v1/bgs/latest/enUS/512x/BG29_813_G_triple.png".to_owned()]
        );
        assert_eq!(
            render_url_paths("BG29_813"),
            vec![
                "/v1/bgs/latest/enUS/512x/BG29_813.png".to_owned(),
                "/v1/render/latest/enUS/512x/BG29_813.png".to_owned(),
            ]
        );
    }

    #[test]
    fn hero_portrait_candidates_and_urls_fallback_skin_to_base_hero() {
        let mk_hero = |id: &str, dbf_id: u32, name: &str, hero_dbf_id: Option<u32>, kind: &str| {
            bg_card_db::Card {
                id: id.to_owned(),
                dbf_id,
                name: name.to_owned(),
                kind: kind.to_owned(),
                tier: None,
                attack: None,
                health: Some(30),
                cost: None,
                pool_minion: false,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id,
                normal_dbf_id: None,
                golden_dbf_id: None,
                races: Vec::new(),
                mechanics: Vec::new(),
            }
        };
        let cards = Arc::new(vec![
            mk_hero("TB_BaconShop_HERO_41", 5001, "Reno Jackson", None, "HERO"),
            mk_hero(
                "TB_BaconShop_HERO_41_SKIN_A",
                5002,
                "Adventure Beauty Reno",
                Some(5001),
                "HERO",
            ),
            mk_hero(
                "TB_BaconShop_HERO_41p",
                5003,
                "Gonna Be Rich!",
                None,
                "HERO_POWER",
            ),
        ]);
        let mut texts = HashMap::new();
        texts.insert(
            "TB_BaconShop_HERO_41p".to_owned(),
            "Make a friendly minion Golden.".to_owned(),
        );
        let assets = SharedAssets::new(egui::Context::default(), cards, Arc::new(texts));

        let info = assets.hero_display_info("TB_BaconShop_HERO_41_SKIN_A", "Adventure Beauty Reno");
        assert_eq!(info.base_id, "TB_BaconShop_HERO_41");
        assert_eq!(info.base_name, "Reno Jackson");
        assert_eq!(info.skin_name.as_deref(), Some("Adventure Beauty Reno"));
        assert_eq!(info.hero_power_name.as_deref(), Some("Gonna Be Rich!"));
        assert_eq!(
            info.hero_power_text.as_deref(),
            Some("Make a friendly minion Golden.")
        );

        let unknown_skin =
            assets.hero_display_info("TB_BaconShop_HERO_41_SKIN_Z", "TB_BaconShop_HERO_41_SKIN_Z");
        assert_eq!(unknown_skin.base_id, "TB_BaconShop_HERO_41");
        assert_eq!(unknown_skin.base_name, "Reno Jackson");
        assert_eq!(unknown_skin.skin_name, None);

        let candidates = assets.hero_portrait_candidates("TB_BaconShop_HERO_41_SKIN_A");
        assert_eq!(
            candidates,
            vec![
                "TB_BaconShop_HERO_41_SKIN_A".to_owned(),
                "TB_BaconShop_HERO_41".to_owned(),
            ]
        );
        assert_eq!(
            hero_portrait_url_paths(&candidates),
            vec![
                (
                    "/v1/heroes/latest/256x/TB_BaconShop_HERO_41_SKIN_A.png".to_owned(),
                    "hero_TB_BaconShop_HERO_41_SKIN_A.png".to_owned(),
                    true,
                ),
                (
                    "/v1/heroes/latest/256x/TB_BaconShop_HERO_41.png".to_owned(),
                    "hero_TB_BaconShop_HERO_41.png".to_owned(),
                    true,
                ),
                (
                    "/v1/256x/TB_BaconShop_HERO_41_SKIN_A.jpg".to_owned(),
                    "port_TB_BaconShop_HERO_41_SKIN_A.jpg".to_owned(),
                    false,
                ),
                (
                    "/v1/256x/TB_BaconShop_HERO_41.jpg".to_owned(),
                    "port_TB_BaconShop_HERO_41.jpg".to_owned(),
                    false,
                ),
            ]
        );
    }

    #[test]
    fn warm_matches_and_live_sim_respect_caps_without_polluting_visible_keys() {
        use super::super::models::{GameMode, RoundEntry, Tribe};
        use bg_state_engine::{MatchModifier, ModifierKind, Phase};

        let mut assets = SharedAssets::new(
            egui::Context::default(),
            Arc::new(Vec::new()),
            Arc::new(HashMap::new()),
        );
        let mk_minion = |id: String, pos: u8| Minion {
            entity_id: u32::from(pos),
            card_id: Some(id),
            position: pos,
            attack: Some(2),
            health: Some(2),
            keywords: Vec::new(),
            golden: None,
            tavern_tier: Some(2),
            enchantments: Vec::new(),
        };

        let records: Vec<MatchRecord> = (0..20)
            .map(|i| MatchRecord {
                is_live: false,
                match_key: format!("match-{i}"),
                db_id: Some(i as i64),
                timestamp_secs: 1_700_000_000 + i as i64,
                date_label: "Nov 26".to_owned(),
                mode: GameMode::Solo,
                hero_card_id: format!("HERO_WARM_{i}"),
                hero: format!("Hero {i}"),
                placement: Some(1),
                is_incomplete: false,
                incomplete_reason: None,
                mmr_after: None,
                mmr_delta: None,
                tribe: Tribe::Dragons,
                duration_mins: 15,
                duration_secs: 0,
                final_board: (0..7)
                    .map(|j| mk_minion(format!("MINION_WARM_{i}_{j}"), j as u8 + 1))
                    .collect(),
                rounds: vec![RoundEntry {
                    round: 10,
                    opponent_hero_id: format!("OPP_HERO_WARM_{i}"),
                    opponent_hero: "Opp".to_owned(),
                    opponent_ghost: false,
                    opponent_tier: 5,
                    friendly_tier: 5,
                    friendly_hp: 30,
                    opponent_hp: 25,
                    predicted_win_pct: None,
                    predicted_tie_pct: None,
                    predicted_loss_pct: None,
                    predicted_lethal_pct: None,
                    predicted_death_pct: None,
                    predicted_avg_dmg_dealt: None,
                    predicted_avg_dmg_taken: None,
                    first_attacker_win_pct: None,
                    second_attacker_win_pct: None,
                    pre_combat: false,
                    partial_effects: 0,
                    omitted_summary: String::new(),
                    actual_damage: None,
                    friendly_hero_power: None,
                    opponent_hero_power: None,
                    order_audit: None,
                    friendly_board: Vec::new(),
                    opponent_board: (0..2)
                        .map(|k| mk_minion(format!("OPP_MINION_{i}_{k}"), k as u8 + 1))
                        .collect(),
                    has_combat: false,
                }],
                hs_build: 0,
                season_tag: String::new(),
                active_mechanic: String::new(),
                decisions: Vec::new(),
                modifiers: vec![
                    MatchModifier {
                        side: CombatSide::Friendly,
                        card_id: format!("MOD_A_{i}"),
                        kind: ModifierKind::TrinketLesser,
                        acquired_turn: 6,
                    },
                    MatchModifier {
                        side: CombatSide::Friendly,
                        card_id: format!("MOD_B_{i}"),
                        kind: ModifierKind::QuestReward,
                        acquired_turn: 4,
                    },
                ],
            })
            .collect();

        assets.warm_matches(&records);

        let sim = LiveSimPayload {
            signature: 42,
            match_number: 1,
            round: 8,
            phase: Phase::Recruit,
            friendly_hero_card_id: "HERO_LIVE_FRIEND".to_owned(),
            friendly_hero: "Friend".to_owned(),
            opponent_round: Some(7),
            opponent_hero_card_id: "HERO_LIVE_OPP".to_owned(),
            opponent_hero: "Opp".to_owned(),
            opponent_is_ghost: false,
            damage_cap: 15,
            friendly_tier: 4,
            opponent_tier: 4,
            friendly_hp: 30,
            opponent_hp: 28,
            friendly_armor: 0,
            opponent_armor: 0,
            friendly_hero_power: Some("HP_LIVE_FRIEND".to_owned()),
            opponent_hero_power: Some("HP_LIVE_OPP".to_owned()),
            friendly_board: (0..7)
                .map(|j| mk_minion(format!("LIVE_F_{j}"), j as u8 + 1))
                .collect(),
            opponent_board: (0..7)
                .map(|j| mk_minion(format!("LIVE_O_{j}"), j as u8 + 1))
                .collect(),
            friendly_modifiers: vec!["LIVE_MOD_F".to_owned()],
            opponent_modifiers: vec!["LIVE_MOD_O".to_owned()],
            active_tribes: Vec::new(),
            opponent_is_first_attack_snapshot: false,
            synthetic_combat: None,
        };
        assets.warm_live_sim(&sim);

        assert!(assets.curr_visible_keys.is_empty());
        assert_eq!(assets.failed_art_count(), 0);
        assert!(assets.hero_portrait_pending.len() <= WARM_HERO_INFLIGHT);
        assert!(assets.portrait_pending.len() <= WARM_PORTRAIT_INFLIGHT);
        assert!(assets.tile_pending.len() <= WARM_TILE_INFLIGHT);
        assert!(assets.hero_portrait_pending.len() + assets.warm_heroes.len() <= WARM_HERO_CAP);
        assert!(assets.portrait_pending.len() + assets.warm_portraits.len() <= WARM_PORTRAIT_CAP);
        assert!(assets.tile_pending.len() + assets.warm_tiles.len() <= WARM_TILE_CAP);
        assert!(!assets.hero_portrait_pending.is_empty());
        assert!(!assets.portrait_pending.is_empty());
        assert!(!assets.tile_pending.is_empty());
    }

    #[test]
    fn large_token_stats_never_overlap() {
        use super::fit_token_stat_font_size;
        use crate::theme::{ThemeMode, apply_theme};
        use eframe::egui::{self, Color32};

        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = ui.painter();
                for width in [44.0_f32, 56.0, 72.0, 96.0, 120.0] {
                    let stroke_r = (width / 50.0).clamp(0.9, 2.2);
                    for (atk, hp) in [
                        ("149", "707"),
                        ("169", "888"),
                        ("1.4k", "701"),
                        ("2.3k", "4.1k"),
                        ("12k", "99k"),
                        ("999", "999"),
                    ] {
                        let initial = width * 0.175;
                        let fitted = fit_token_stat_font_size(
                            p,
                            atk,
                            hp,
                            width,
                            (0.26, 0.75),
                            stroke_r,
                            initial,
                        );
                        let atk_w = p
                            .layout_no_wrap(
                                atk.to_owned(),
                                super::hs_title(fitted),
                                Color32::WHITE,
                            )
                            .size()
                            .x;
                        let hp_w = p
                            .layout_no_wrap(
                                hp.to_owned(),
                                super::hs_title(fitted),
                                Color32::WHITE,
                            )
                            .size()
                            .x;
                        let atk_right = 0.26 * width + atk_w * 0.5 + stroke_r;
                        let hp_left = 0.75 * width - hp_w * 0.5 - stroke_r;
                        assert!(
                            atk_right <= hp_left - 1.5,
                            "width={width} {atk}/{hp}: atk_right={atk_right} too close/overlapping hp_left={hp_left} (font={fitted})"
                        );
                    }
                }
            });
        });
    }

    #[test]
    fn token_oval_geometry_tucks_into_normal_and_golden_border_rims() {
        let tokens_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/tokens");
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 118.0));
        let (framed, center, radius) = SharedAssets::token_oval_geometry(rect);
        for file in ["minion-border.png", "minion-border-golden.png"] {
            let img = image::open(tokens_dir.join(file))
                .unwrap_or_else(|e| panic!("failed to open {file}: {e}"))
                .to_rgba8();
            let (w, h) = img.dimensions();
            for deg in (0..360).step_by(5) {
                let rad = f32::to_radians(deg as f32);
                for (tag, scale) in [("inner", 0.979_f32), ("outer", 1.0_f32)] {
                    let px = center.x + radius.x * scale * rad.cos();
                    let py = center.y + radius.y * scale * rad.sin();
                    let ix = (((px - framed.left()) / framed.width()) * w as f32)
                        .round()
                        .clamp(0.0, (w - 1) as f32) as u32;
                    let iy = (((py - framed.top()) / framed.height()) * h as f32)
                        .round()
                        .clamp(0.0, (h - 1) as f32) as u32;
                    let alpha = img.get_pixel(ix, iy)[3];
                    assert!(
                        alpha >= 180,
                        "{file} {tag} edge at {deg} deg mapped to ({ix},{iy}) with alpha={alpha} < 180"
                    );
                }
            }
        }

        let mut mask_img =
            image::RgbaImage::from_pixel(100, 120, image::Rgba([255, 255, 255, 255]));
        oval_mask(&mut mask_img);
        assert_eq!(mask_img.get_pixel(0, 0)[3], 0);
        assert_eq!(mask_img.get_pixel(50, 60)[3], 255);
        assert_eq!(mask_img.get_pixel(50, 3)[3], 255);
    }

    #[test]
    fn trinket_and_hero_power_frames_have_no_blue_mana_gem_and_bg_coin_decodes() {
        let tokens_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/tokens");
        for file in ["trinket-frame.png", "hero-power-frame.png"] {
            let bytes = std::fs::read(tokens_dir.join(file))
                .unwrap_or_else(|e| panic!("failed to read {file}: {e}"));
            let ci =
                decode_png_rgba(&bytes, false).unwrap_or_else(|| panic!("failed to decode {file}"));
            assert!(ci.width() >= 100 && ci.height() >= 100);
            let half_h = ci.height() / 2;
            let blue_pixels = ci
                .pixels
                .iter()
                .take(ci.width() * half_h)
                .filter(|p| p.a() > 40 && p.b() > p.r().saturating_add(35))
                .count();
            assert_eq!(
                blue_pixels, 0,
                "{file} upper half must have zero blue mana-gem pixels, found {blue_pixels}"
            );
        }

        let coin_bytes = std::fs::read(tokens_dir.join("bg-coin.png")).expect("read bg-coin.png");
        let coin = decode_png_rgba(&coin_bytes, false).expect("decode bg-coin.png");
        assert_eq!(coin.size, [128, 128]);
        assert_eq!(coin.pixels[0].a(), 0);
        let center_px = coin.pixels[(coin.height() / 2) * coin.width() + (coin.width() / 2)];
        assert!(center_px.a() > 240);
        assert!(center_px.r() > 180 && center_px.g() > 130 && center_px.b() < center_px.g());
    }

    #[test]
    fn coin_cost_resolution_for_trinkets_modifiers_and_hero_powers() {
        let mk_card =
            |id: &str, kind: &str, cost: Option<u8>, mechanics: &[&str]| bg_card_db::Card {
                id: id.to_owned(),
                dbf_id: 1,
                name: id.to_owned(),
                kind: kind.to_owned(),
                tier: None,
                attack: None,
                health: None,
                cost,
                pool_minion: false,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: None,
                races: Vec::new(),
                mechanics: mechanics.iter().map(|s| (*s).to_owned()).collect(),
            };

        let paid_trinket = mk_card("BG30_MagicItem_301", "BATTLEGROUND_TRINKET", Some(2), &[]);
        assert_eq!(
            super::modifier_coin_cost_for_card(Some(&paid_trinket), &paid_trinket.id),
            Some(2)
        );
        let free_trinket = mk_card("BG30_MagicItem_303", "BATTLEGROUND_TRINKET", Some(0), &[]);
        assert_eq!(
            super::modifier_coin_cost_for_card(Some(&free_trinket), &free_trinket.id),
            Some(0)
        );

        let anomaly = mk_card("BG27_Anomaly_100", "BATTLEGROUND_ANOMALY", Some(0), &[]);
        assert_eq!(
            super::modifier_coin_cost_for_card(Some(&anomaly), &anomaly.id),
            None
        );
        let quest = mk_card("BG27_Reward_501", "BATTLEGROUND_QUEST_REWARD", Some(0), &[]);
        assert_eq!(
            super::modifier_coin_cost_for_card(Some(&quest), &quest.id),
            None
        );

        let active_hp_2 = mk_card("BG20_HERO_101p", "HERO_POWER", Some(2), &[]);
        assert_eq!(
            super::hero_power_coin_cost_for_card(Some(&active_hp_2), Some("Give +2/+2.")),
            Some(2)
        );

        let holmes_hp = mk_card("BG23_HERO_303p2", "HERO_POWER", Some(0), &[]);
        assert_eq!(
            super::hero_power_coin_cost_for_card(
                Some(&holmes_hp),
                Some("[x]Look at 2 minions.\nGuess which one your next opponent had last combat."),
            ),
            Some(0)
        );

        let passive_text_hp = mk_card("BG22_HERO_000p_t1", "HERO_POWER", Some(0), &[]);
        assert_eq!(
            super::hero_power_coin_cost_for_card(
                Some(&passive_text_hp),
                Some("[x]<b>Passive.</b> Start of Combat: Deal 2 damage."),
            ),
            None
        );

        let trigger_hp = mk_card("BG21_HERO_000p", "HERO_POWER", Some(0), &["TRIGGER_VISUAL"]);
        assert_eq!(
            super::hero_power_coin_cost_for_card(
                Some(&trigger_hp),
                Some("Give 1 random friendly minion +1/+1."),
            ),
            None
        );

        let start_game_hp = mk_card("BG21_HERO_030p", "HERO_POWER", Some(0), &[]);
        assert_eq!(
            super::hero_power_coin_cost_for_card(
                Some(&start_game_hp),
                Some("[x]Start the game with a 2/1 Shredder."),
            ),
            None
        );

        let on_turn_hp = mk_card("BG30_HERO_304p", "HERO_POWER", Some(0), &[]);
        assert_eq!(
            super::hero_power_coin_cost_for_card(
                Some(&on_turn_hp),
                Some("[x]On Turn 5, choose a Lesser <b>Trinket</b> to buy."),
            ),
            None
        );
    }

    #[test]
    fn disk_cache_eviction_preserves_recently_read_entries_lru() {
        let dir = std::env::temp_dir().join(format!("cinder_disk_lru_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let p_old_touched = dir.join("old_touched.png");
        let p_old_untouched = dir.join("old_untouched.png");
        let p_newer = dir.join("newer.png");
        let payload = vec![7u8; 64];

        for path in [&p_old_touched, &p_old_untouched, &p_newer] {
            fs::write(path, &payload).unwrap();
        }
        let now = SystemTime::now();
        let old_time = now - std::time::Duration::from_secs(300);
        let mid_time = now - std::time::Duration::from_secs(200);
        let new_time = now - std::time::Duration::from_secs(100);
        fs::OpenOptions::new()
            .write(true)
            .open(&p_old_touched)
            .unwrap()
            .set_modified(old_time)
            .unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&p_old_untouched)
            .unwrap()
            .set_modified(mid_time)
            .unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&p_newer)
            .unwrap()
            .set_modified(new_time)
            .unwrap();

        super::touch_disk_cache_mtime(&p_old_touched, std::time::Duration::ZERO);
        super::enforce_disk_cache_cap(&dir, 128);

        assert!(
            p_old_touched.exists(),
            "recently read entry must survive LRU"
        );
        assert!(p_newer.exists(), "newer entry must survive LRU");
        assert!(
            !p_old_untouched.exists(),
            "oldest unread entry must be evicted"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn blizzard_card_url_resolves_en_ru_and_golden_ids() {
        let mut cards = vec![
            bg_card_db::Card {
                id: "BG23_318".to_owned(),
                dbf_id: 94123,
                name: "Leeroy the Reckless".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(5),
                attack: Some(6),
                health: Some(2),
                cost: Some(3),
                pool_minion: true,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: Some(94124),
                races: Vec::new(),
                mechanics: Vec::new(),
            },
            bg_card_db::Card {
                id: "BG23_318_G".to_owned(),
                dbf_id: 94124,
                name: "Leeroy the Reckless".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(5),
                attack: Some(12),
                health: Some(4),
                cost: Some(3),
                pool_minion: false,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: Some(94123),
                golden_dbf_id: None,
                races: Vec::new(),
                mechanics: Vec::new(),
            },
        ];
        cards.sort_by(|a, b| a.id.cmp(&b.id));
        let mut assets = SharedAssets::new(
            egui::Context::default(),
            Arc::new(cards),
            Arc::new(HashMap::new()),
        );

        assert_eq!(
            assets.card_blizzard_url("BG23_318").as_deref(),
            Some("https://hearthstone.blizzard.com/en-us/battlegrounds/94123")
        );
        assert_eq!(
            assets.card_blizzard_url("BG23_318_G").as_deref(),
            Some("https://hearthstone.blizzard.com/en-us/battlegrounds/94123")
        );

        assets.set_language(crate::i18n::Language::Ru);
        assert_eq!(
            assets.card_blizzard_url("BG23_318").as_deref(),
            Some("https://hearthstone.blizzard.com/ru-ru/battlegrounds/94123")
        );
        assert_eq!(
            assets.card_blizzard_url("BG23_318_G").as_deref(),
            Some("https://hearthstone.blizzard.com/ru-ru/battlegrounds/94123")
        );
        assert_eq!(assets.card_blizzard_url(""), None);
    }

    #[test]
    fn placeholder_hero_card_name_uses_localized_choosing_label() {
        let card = bg_card_db::Card {
            id: super::super::models::PLACEHOLDER_HERO_ID.to_owned(),
            dbf_id: 99999,
            name: "BaconPHhero".to_owned(),
            kind: "HERO".to_owned(),
            tier: None,
            attack: None,
            health: Some(30),
            cost: None,
            pool_minion: false,
            pool_spell: false,
            duos_exclusive: false,
            buddy: false,
            hero_dbf_id: None,
            normal_dbf_id: None,
            golden_dbf_id: None,
            races: Vec::new(),
            mechanics: Vec::new(),
        };
        let mut assets = SharedAssets::new(
            egui::Context::default(),
            Arc::new(vec![card]),
            Arc::new(HashMap::new()),
        );
        assets.set_language(crate::i18n::Language::En);
        assert_eq!(
            assets.card_name(super::super::models::PLACEHOLDER_HERO_ID),
            "Choosing hero…"
        );
        assert_eq!(assets.card_name("BaconPHhero"), "Choosing hero…");

        assets.set_language(crate::i18n::Language::Ru);
        assert_eq!(
            assets.card_name(super::super::models::PLACEHOLDER_HERO_ID),
            "Выбор героя…"
        );
        assert_eq!(assets.card_name("BaconPHhero"), "Выбор героя…");
    }

    #[test]
    fn trim_companion_textures_drops_hover_cards_while_preserving_portraits_and_tiles() {
        let ctx = egui::Context::default();
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mk_tex = |name: &str| {
            ctx.load_texture(
                name,
                egui::ColorImage::filled([2, 2], egui::Color32::WHITE),
                egui::TextureOptions::LINEAR,
            )
        };
        assets.portraits.insert(
            "BG21_015".to_owned(),
            CachedTex {
                texture: Some(mk_tex("p")),
                last_used: 1,
            },
        );
        assets.hero_portraits.insert(
            "TB_BaconShop_HERO_18".to_owned(),
            CachedTex {
                texture: Some(mk_tex("h")),
                last_used: 2,
            },
        );
        assets.square_tiles.insert(
            "BG30_MagicItem_930".to_owned(),
            CachedTex {
                texture: Some(mk_tex("t")),
                last_used: 3,
            },
        );
        assets.hover_cards.insert(
            "BG21_015".to_owned(),
            CachedTex {
                texture: Some(mk_tex("hv")),
                last_used: 4,
            },
        );

        assets.trim_companion_textures();

        assert!(assets.hover_cards.is_empty());
        assert!(assets.portraits.contains_key("BG21_015"));
        assert!(assets.hero_portraits.contains_key("TB_BaconShop_HERO_18"));
        assert!(assets.square_tiles.contains_key("BG30_MagicItem_930"));
    }
}
