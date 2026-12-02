#[path = "../visuals/asset_cache.rs"]
pub mod asset_cache;

use self::asset_cache::{
    AssetCache, Layer, TIERS, base_id, bundled_portrait_bytes, is_golden, trim_white_pillarbox,
};
use super::{
    pool::PoolCard,
    style::{hs_rules, hs_rules_bold, hs_title},
};
use crate::i18n::{Language, hsjson_render_paths, keyword_label, render_cache_filename};
use bg_state_engine::Minion;
use eframe::egui::{
    self, Color32, ColorImage, Context, CornerRadius, FontId, Id, Order, Pos2, Rect, Shape, Stroke,
    TextureHandle, TextureId, Vec2, epaint::TextShape,
};
use image::{RgbaImage, imageops::FilterType};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::SystemTime,
};

const STRIPS_BYTES: &[u8] = include_bytes!("../../assets/overlay/strips.bin");
const STRIPS_INDEX: &str = include_str!("../../assets/overlay/strips.json");
const PORTRAITS_INDEX: &str = include_str!("../../assets/overlay/portraits.json");
const BGS_CARDS_INDEX: &str = include_str!("../../assets/overlay/bgs_cards.json");
const MODIFIER_TILE_BYTES: &[u8] = include_bytes!("../../assets/cards/modifier_tiles.bin");
const MODIFIER_TILE_INDEX: &str = include_str!("../../assets/cards/modifier_tiles.json");

const MAX_HOVER_CARDS: usize = 16;
const MAX_HOVER_PORTRAITS: usize = 24;
const MAX_DYNAMIC_STRIPS: usize = 448;
const MAX_STRIP_PENDING: usize = 96;
const MAX_READ_BYTES: usize = 4 * 1024 * 1024;
const MAX_DISK_CACHE_BYTES: u64 = 50 * 1024 * 1024;
const ART_HOST: &str = "art.hearthstonejson.com";

const TRIBE_ICONS: &[(&str, &[u8])] = &[
    (
        "aberration",
        include_bytes!("../../assets/overlay/tribes/aberration.png"),
    ),
    (
        "beast",
        include_bytes!("../../assets/overlay/tribes/beast.png"),
    ),
    (
        "demon",
        include_bytes!("../../assets/overlay/tribes/demon.png"),
    ),
    (
        "dragon",
        include_bytes!("../../assets/overlay/tribes/dragon.png"),
    ),
    (
        "elemental",
        include_bytes!("../../assets/overlay/tribes/elemental.png"),
    ),
    (
        "mech",
        include_bytes!("../../assets/overlay/tribes/mech.png"),
    ),
    (
        "murloc",
        include_bytes!("../../assets/overlay/tribes/murloc.png"),
    ),
    (
        "naga",
        include_bytes!("../../assets/overlay/tribes/naga.png"),
    ),
    (
        "pirate",
        include_bytes!("../../assets/overlay/tribes/pirate.png"),
    ),
    (
        "quilboar",
        include_bytes!("../../assets/overlay/tribes/quilboar.png"),
    ),
    (
        "undead",
        include_bytes!("../../assets/overlay/tribes/undead.png"),
    ),
    ("all", include_bytes!("../../assets/overlay/tribes/all.png")),
    (
        "neutral",
        include_bytes!("../../assets/overlay/tribes/neutral.png"),
    ),
    (
        "spell",
        include_bytes!("../../assets/overlay/tribes/spell.png"),
    ),
];

macro_rules! premium_layers {
    ($($name:ident => $file:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Hash, PartialEq, Eq)]
        enum FrameLayer { $($name),+ }
        const FRAME_LAYERS: &[(FrameLayer, &[u8])] = &[$(
            (FrameLayer::$name, include_bytes!($file)),
        )+];
    };
}

premium_layers!(
    BasePremium => "../../assets/cards/card-base-minion-premium.png",
    FramePremium => "../../assets/cards/card-frame-minion-premium-neutral.png",
    ElitePremium => "../../assets/cards/card-elite-minion-premium.png",
    NamePremium => "../../assets/cards/card-name-banner-minion-premium.png",
    AttackPremium => "../../assets/cards/card-attack-minion-premium.png",
    HealthPremium => "../../assets/cards/card-health-premium.png",
    RacePremium => "../../assets/cards/card-race-banner-premium.png",
    TokenRally => "../../assets/tokens/minion-rally.png",
    TokenPoisonous => "../../assets/tokens/minion-poisonous.png",
    TripleBadge => "../../assets/overlay/triple.png",
);

enum DecodeReq {
    Strip(String),
    #[allow(dead_code)]
    SquareTile(String),
    HoverCard {
        key: String,
        candidates: Vec<String>,
        allow_local: bool,
        is_golden: bool,
    },
    Portrait(String),
}

enum NetJob {
    NormalHover(String, Vec<String>),
    GoldenHover(String, Vec<String>),
    Portrait(String),
    Strip(String),
}

struct NetQueue {
    normal: VecDeque<(String, Vec<String>)>,
    golden: VecDeque<NetJob>,
    strips: VecDeque<String>,
    closed: bool,
}

impl NetQueue {
    fn new() -> Self {
        Self {
            normal: VecDeque::new(),
            golden: VecDeque::new(),
            strips: VecDeque::new(),
            closed: false,
        }
    }

    fn push_normal(&mut self, key: String, candidates: Vec<String>) -> Option<DecodedMsg> {
        self.normal.retain(|(k, _)| k != &key);
        let dropped = if self.normal.len() >= 2 {
            self.normal
                .pop_front()
                .map(|(old_key, _)| DecodedMsg::HoverDropped(old_key))
        } else {
            None
        };
        self.normal.push_back((key, candidates));
        dropped
    }

    fn push_golden(&mut self, job: NetJob) -> Option<DecodedMsg> {
        let key_to_dedup = match &job {
            NetJob::GoldenHover(k, _) => k.as_str(),
            NetJob::Portrait(id) => id.as_str(),
            _ => "",
        };
        if !key_to_dedup.is_empty() {
            self.golden.retain(|existing| match existing {
                NetJob::GoldenHover(k, _) => k != key_to_dedup,
                NetJob::Portrait(id) => id != key_to_dedup,
                _ => true,
            });
        }
        let dropped = if self.golden.len() >= 3 {
            match self.golden.pop_front() {
                Some(NetJob::GoldenHover(k, _)) => Some(DecodedMsg::HoverDropped(k)),
                Some(NetJob::Portrait(id)) => Some(DecodedMsg::PortraitDropped(id)),
                _ => None,
            }
        } else {
            None
        };
        self.golden.push_back(job);
        dropped
    }

    fn push_strip(&mut self, id: String) -> Option<DecodedMsg> {
        if self.strips.iter().any(|k| k == &id) {
            return None;
        }
        let dropped = if self.strips.len() >= MAX_STRIP_PENDING {
            self.strips.pop_front().map(DecodedMsg::StripDropped)
        } else {
            None
        };
        self.strips.push_back(id);
        dropped
    }

    fn pop(&mut self) -> Option<NetJob> {
        if let Some((key, candidates)) = self.normal.pop_back() {
            return Some(NetJob::NormalHover(key, candidates));
        }
        if let Some(job) = self.golden.pop_back() {
            return Some(job);
        }
        if let Some(id) = self.strips.pop_front() {
            return Some(NetJob::Strip(id));
        }
        None
    }
}

enum HoverTexState {
    Loaded(TextureId, Vec2),
    Pending,
    Failed,
}

enum DecodedMsg {
    FrameLayer(FrameLayer, ColorImage),
    TribeIcon(&'static str, ColorImage),
    DynamicStrip(String, Option<ColorImage>),
    SquareTile(String, Option<ColorImage>),
    HoverCard(String, Option<ColorImage>),
    HoverTransientErr(String),
    HoverDropped(String),
    PortraitDropped(String),
    StripDropped(String),
    Portrait(String, Option<ColorImage>),
}

struct CachedTex {
    texture: Option<TextureHandle>,
    last_used: u64,
    alpha_spans: Vec<[f32; 4]>,
}

/// Manages all HDT overlay visual assets with near-0 idle RAM:
/// - Preloads tiny HDT tribe icons, tier shields, square hero/trinket tiles, and horizontal card strips.
/// - Lazily seeks & decodes official Unity `v1/bgs/` card PNGs and Golden portrait art from disk on hover,
///   capped by a strict 16-texture GPU LRU cache (`MAX_HOVER_CARDS = 16`), falling back to `bgs_cache/`
///   and a priority/LIFO 4-thread WinHTTP Keep-Alive pool for all 11 tribes.
pub struct OverlayAssets {
    tokens: AssetCache,
    locale: Arc<AtomicU8>,
    requests: SyncSender<DecodeReq>,
    decoded: Receiver<DecodedMsg>,
    net_queue: Arc<(Mutex<NetQueue>, Condvar)>,
    strip_pending: HashSet<String>,
    tile_pending: HashSet<String>,
    hover_pending: HashSet<String>,
    portrait_pending: HashSet<String>,
    frame_layers: HashMap<FrameLayer, TextureHandle>,
    base_premium_spans: Vec<[f32; 4]>,
    tribe_icons: HashMap<&'static str, TextureHandle>,
    strips: HashMap<String, CachedTex>,
    square_tiles: HashMap<String, Option<TextureHandle>>,
    hover_cards: HashMap<String, CachedTex>,
    portraits: HashMap<String, CachedTex>,
    clock: u64,
}

impl Drop for OverlayAssets {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.net_queue;
        if let Ok(mut q) = lock.lock() {
            q.closed = true;
            cvar.notify_all();
        }
    }
}

static REGISTERED_OVERLAY_VIEWPORTS: Mutex<Vec<egui::ViewportId>> = Mutex::new(Vec::new());
static ROOT_COMPANION_VISIBLE: AtomicBool = AtomicBool::new(true);
static ROOT_COMPANION_OCCLUDED: AtomicBool = AtomicBool::new(false);

#[allow(dead_code)]
pub fn set_root_companion_visible(visible: bool) {
    ROOT_COMPANION_VISIBLE.store(visible, Ordering::Release);
}

#[allow(dead_code)]
pub fn is_root_companion_visible() -> bool {
    ROOT_COMPANION_VISIBLE.load(Ordering::Acquire)
}

#[allow(dead_code)]
pub fn set_root_companion_occluded(occluded: bool) -> bool {
    ROOT_COMPANION_OCCLUDED.swap(occluded, Ordering::AcqRel)
}

#[allow(dead_code)]
pub fn should_repaint_root_companion() -> bool {
    is_root_companion_visible() && !ROOT_COMPANION_OCCLUDED.load(Ordering::Acquire)
}

pub fn request_repaint_root_companion(ctx: &Context) {
    if should_repaint_root_companion() {
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }
}

/// Records the active deferred overlay viewports registered by `ROOT` via `show_viewport_deferred`.
/// Call with `&[]` during teardown so worker threads never call `request_repaint_of` on an
/// unregistered `ViewportId` (which causes `egui` to open a phantom `"egui window"`).
#[allow(dead_code)]
pub fn set_registered_overlay_viewports(ids: &[egui::ViewportId]) {
    if let Ok(mut reg) = REGISTERED_OVERLAY_VIEWPORTS.lock()
        && reg.as_slice() != ids
    {
        reg.clear();
        reg.extend_from_slice(ids);
    }
}

#[allow(dead_code)]
pub fn is_overlay_viewport_registered(id: egui::ViewportId) -> bool {
    REGISTERED_OVERLAY_VIEWPORTS
        .lock()
        .is_ok_and(|reg| reg.contains(&id))
}

#[allow(dead_code)]
pub fn request_repaint_registered_overlay(ctx: &Context, id: egui::ViewportId) {
    if is_overlay_viewport_registered(id) {
        ctx.request_repaint_of(id);
    }
}

pub fn request_repaint_registered_overlays(ctx: &Context) {
    let ids = REGISTERED_OVERLAY_VIEWPORTS
        .lock()
        .map(|reg| reg.clone())
        .unwrap_or_default();
    for id in ids {
        ctx.request_repaint_of(id);
    }
}

impl OverlayAssets {
    pub fn new(ctx: Context) -> Self {
        let tokens = AssetCache::new(ctx.clone(), None);
        let cache_dir = resolve_bgs_cache_dir();

        let (requests, incoming) = sync_channel::<DecodeReq>(128);
        let (ready, decoded) = sync_channel::<DecodedMsg>(512);
        let net_queue = Arc::new((Mutex::new(NetQueue::new()), Condvar::new()));
        let locale = Arc::new(AtomicU8::new(crate::i18n::current_lang().to_u8()));

        for _ in 0..4 {
            let nq = Arc::clone(&net_queue);
            let worker_ready = ready.clone();
            let worker_ctx = ctx.clone();
            let worker_cache_dir = cache_dir.clone();
            let worker_locale = Arc::clone(&locale);
            thread::spawn(move || {
                let mut http: Option<WinHttpSession> = None;
                let (lock, cvar) = &*nq;
                loop {
                    let job = {
                        let Ok(mut q) = lock.lock() else {
                            return;
                        };
                        loop {
                            if q.closed {
                                return;
                            }
                            if let Some(job) = q.pop() {
                                break job;
                            }
                            let Ok(next) = cvar.wait(q) else {
                                return;
                            };
                            q = next;
                        }
                    };
                    let msg = match job {
                        NetJob::Strip(id) => {
                            let img = fetch_strip_from_cache_or_net(
                                worker_cache_dir.as_deref(),
                                &id,
                                &mut http,
                            );
                            DecodedMsg::DynamicStrip(id, img)
                        }
                        NetJob::NormalHover(key, candidates)
                        | NetJob::GoldenHover(key, candidates) => {
                            let lang = Language::from_u8(worker_locale.load(Ordering::Relaxed));
                            match fetch_hover_card_from_cache_or_net(
                                worker_cache_dir.as_deref(),
                                &candidates,
                                lang,
                                &mut http,
                            ) {
                                HoverFetchOutcome::Loaded(img) => {
                                    DecodedMsg::HoverCard(key, Some(img))
                                }
                                HoverFetchOutcome::NotFound => DecodedMsg::HoverCard(key, None),
                                HoverFetchOutcome::TransientErr => {
                                    DecodedMsg::HoverTransientErr(key)
                                }
                            }
                        }
                        NetJob::Portrait(id) => {
                            let img = fetch_portrait_from_cache_or_net(
                                worker_cache_dir.as_deref(),
                                &id,
                                &mut http,
                            );
                            DecodedMsg::Portrait(id, img)
                        }
                    };
                    if worker_ready.send(msg).is_err() {
                        return;
                    }
                    request_repaint_registered_overlays(&worker_ctx);
                    request_repaint_root_companion(&worker_ctx);
                }
            });
        }

        let decoder_nq = Arc::clone(&net_queue);
        let decoder_locale = Arc::clone(&locale);
        thread::spawn(move || {
            let send = |msg: DecodedMsg, wake: bool| {
                let ok = ready.send(msg).is_ok();
                if ok && wake {
                    request_repaint_registered_overlays(&ctx);
                    request_repaint_root_companion(&ctx);
                }
                ok
            };

            let overlay_dir = resolve_overlay_assets_dir();
            let strip_ranges: HashMap<String, [usize; 2]> =
                serde_json::from_str(STRIPS_INDEX).expect("bundled overlay strips index");
            let tile_ranges: HashMap<String, [usize; 2]> =
                serde_json::from_str(MODIFIER_TILE_INDEX).expect("bundled modifier tile index");
            let portrait_ranges: HashMap<String, [u64; 2]> =
                serde_json::from_str(PORTRAITS_INDEX).expect("bundled overlay portraits index");
            let bgs_card_ranges: HashMap<String, [u64; 2]> =
                serde_json::from_str(BGS_CARDS_INDEX).expect("bundled overlay bgs cards index");

            // 1. Decode HDT TribeIcons & Golden frame layers
            for &(key, bytes) in TRIBE_ICONS {
                if let Ok(img) = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                {
                    let rgba = img.to_rgba8();
                    let ci = ColorImage::from_rgba_unmultiplied(
                        [rgba.width() as usize, rgba.height() as usize],
                        rgba.as_raw(),
                    );
                    if !send(DecodedMsg::TribeIcon(key, ci), false) {
                        return;
                    }
                }
            }
            for &(layer, bytes) in FRAME_LAYERS {
                if let Ok(img) = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                {
                    let rgba = img.to_rgba8();
                    let ci = ColorImage::from_rgba_unmultiplied(
                        [rgba.width() as usize, rgba.height() as usize],
                        rgba.as_raw(),
                    );
                    if !send(DecodedMsg::FrameLayer(layer, ci), false) {
                        return;
                    }
                }
            }
            request_repaint_registered_overlays(&ctx);
            request_repaint_root_companion(&ctx);

            // 2. Open lazy byte-range asset files for hover previews & Golden portraits
            let mut bgs_file = overlay_dir
                .as_ref()
                .and_then(|d| File::open(d.join("bgs_cards.bin")).ok());
            let mut port_file = overlay_dir
                .as_ref()
                .and_then(|d| File::open(d.join("portraits.bin")).ok());

            let (lock, cvar) = &*decoder_nq;
            for req in incoming {
                match req {
                    DecodeReq::Strip(id) => {
                        let local = strip_ranges
                            .get(&id)
                            .and_then(|&[start, end]| {
                                STRIPS_BYTES.get(start..end).and_then(decode_prebuilt_strip)
                            })
                            .or_else(|| load_strip_from_cache(cache_dir.as_deref(), &id));
                        if let Some(ci) = local {
                            if !send(DecodedMsg::DynamicStrip(id, Some(ci)), true) {
                                return;
                            }
                        } else if let Ok(mut q) = lock.lock() {
                            let dropped = q.push_strip(id);
                            cvar.notify_one();
                            drop(q);
                            if let Some(msg) = dropped
                                && !send(msg, false)
                            {
                                return;
                            }
                        }
                    }
                    DecodeReq::SquareTile(id) => {
                        let img = tile_ranges.get(&id).and_then(|&[start, end]| {
                            MODIFIER_TILE_BYTES.get(start..end).and_then(|bytes| {
                                let rgba = image::load_from_memory_with_format(
                                    bytes,
                                    image::ImageFormat::Jpeg,
                                )
                                .ok()?
                                .to_rgba8();
                                Some(ColorImage::from_rgba_unmultiplied(
                                    [rgba.width() as usize, rgba.height() as usize],
                                    rgba.as_raw(),
                                ))
                            })
                        });
                        if !send(DecodedMsg::SquareTile(id, img), true) {
                            return;
                        }
                    }
                    DecodeReq::HoverCard {
                        key,
                        candidates,
                        allow_local,
                        is_golden,
                    } => {
                        let local = allow_local
                            .then(|| bgs_card_ranges.get(&key).copied())
                            .flatten()
                            .and_then(|[start, end]| {
                                bgs_file
                                    .as_mut()
                                    .and_then(|f| read_range(f, start, end))
                                    .and_then(|bytes| decode_png_rgba(&bytes))
                            })
                            .or_else(|| {
                                let lang =
                                    Language::from_u8(decoder_locale.load(Ordering::Relaxed));
                                load_hover_card_from_cache(cache_dir.as_deref(), &candidates, lang)
                            });
                        if let Some(ci) = local {
                            if !send(DecodedMsg::HoverCard(key, Some(ci)), true) {
                                return;
                            }
                        } else if let Ok(mut q) = lock.lock() {
                            let dropped = if is_golden {
                                q.push_golden(NetJob::GoldenHover(key, candidates))
                            } else {
                                q.push_normal(key, candidates)
                            };
                            cvar.notify_one();
                            drop(q);
                            if let Some(msg) = dropped
                                && !send(msg, false)
                            {
                                return;
                            }
                        }
                    }
                    DecodeReq::Portrait(id) => {
                        let local = portrait_ranges
                            .get(&id)
                            .and_then(|&[start, end]| {
                                port_file
                                    .as_mut()
                                    .and_then(|f| read_range(f, start, end))
                                    .and_then(|bytes| decode_portrait_bytes(&bytes))
                            })
                            .or_else(|| load_portrait_from_cache(cache_dir.as_deref(), &id))
                            .or_else(|| {
                                bundled_portrait_bytes(&id).and_then(decode_portrait_bytes)
                            });
                        if let Some(ci) = local {
                            if !send(DecodedMsg::Portrait(id, Some(ci)), true) {
                                return;
                            }
                        } else if let Ok(mut q) = lock.lock() {
                            let dropped = q.push_golden(NetJob::Portrait(id));
                            cvar.notify_one();
                            drop(q);
                            if let Some(msg) = dropped
                                && !send(msg, false)
                            {
                                return;
                            }
                        }
                    }
                }
            }
            if let Ok(mut q) = lock.lock() {
                q.closed = true;
                cvar.notify_all();
            }
        });

        Self {
            tokens,
            locale,
            requests,
            decoded,
            net_queue,
            strip_pending: HashSet::new(),
            tile_pending: HashSet::new(),
            hover_pending: HashSet::new(),
            portrait_pending: HashSet::new(),
            frame_layers: HashMap::new(),
            base_premium_spans: Vec::new(),
            tribe_icons: HashMap::new(),
            strips: HashMap::new(),
            square_tiles: HashMap::new(),
            hover_cards: HashMap::new(),
            portraits: HashMap::new(),
            clock: 0,
        }
    }

    pub fn poll(&mut self, ctx: &Context) {
        self.tokens.poll(ctx);
        while let Ok(msg) = self.decoded.try_recv() {
            match msg {
                DecodedMsg::FrameLayer(layer, ci) => {
                    if layer == FrameLayer::BasePremium {
                        self.base_premium_spans = compute_alpha_spans(&ci, 2);
                    }
                    self.frame_layers.insert(
                        layer,
                        ctx.load_texture("overlay-frame", ci, egui::TextureOptions::LINEAR),
                    );
                }
                DecodedMsg::TribeIcon(key, ci) => {
                    self.tribe_icons.insert(
                        key,
                        ctx.load_texture(format!("tribe-{key}"), ci, egui::TextureOptions::LINEAR),
                    );
                }
                DecodedMsg::DynamicStrip(id, ci) => {
                    self.strip_pending.remove(&id);
                    let tex = ci.map(|c| {
                        ctx.load_texture(format!("strip-{id}"), c, egui::TextureOptions::LINEAR)
                    });
                    self.clock += 1;
                    self.strips.insert(
                        id,
                        CachedTex {
                            texture: tex,
                            last_used: self.clock,
                            alpha_spans: Vec::new(),
                        },
                    );
                }
                DecodedMsg::SquareTile(id, ci) => {
                    self.tile_pending.remove(&id);
                    let tex = ci.map(|c| {
                        ctx.load_texture(format!("sq-{id}"), c, egui::TextureOptions::LINEAR)
                    });
                    self.square_tiles.insert(id, tex);
                }
                DecodedMsg::HoverCard(id, ci) => {
                    self.hover_pending.remove(&id);
                    let alpha_spans = ci
                        .as_ref()
                        .map(|c| compute_alpha_spans(c, 2))
                        .unwrap_or_default();
                    let tex = ci.map(|c| {
                        ctx.load_texture(format!("bgs-hover-{id}"), c, egui::TextureOptions::LINEAR)
                    });
                    self.hover_cards.insert(
                        id,
                        CachedTex {
                            texture: tex,
                            last_used: self.clock,
                            alpha_spans,
                        },
                    );
                }
                DecodedMsg::HoverTransientErr(id) | DecodedMsg::HoverDropped(id) => {
                    self.hover_pending.remove(&id);
                }
                DecodedMsg::PortraitDropped(id) => {
                    self.portrait_pending.remove(&id);
                }
                DecodedMsg::StripDropped(id) => {
                    self.strip_pending.remove(&id);
                }
                DecodedMsg::Portrait(id, ci) => {
                    self.portrait_pending.remove(&id);
                    let tex = ci.map(|c| {
                        ctx.load_texture(format!("port-{id}"), c, egui::TextureOptions::LINEAR)
                    });
                    self.portraits.insert(
                        id,
                        CachedTex {
                            texture: tex,
                            last_used: self.clock,
                            alpha_spans: Vec::new(),
                        },
                    );
                }
            }
        }
        evict_lru(&mut self.strips, MAX_DYNAMIC_STRIPS);
        evict_lru(&mut self.hover_cards, MAX_HOVER_CARDS);
        evict_lru(&mut self.portraits, MAX_HOVER_PORTRAITS);
    }

    pub fn tier_icon(&self, tier: u8) -> Option<TextureId> {
        let idx = usize::from(tier.checked_sub(1)?);
        self.tokens.layer(*TIERS.get(idx)?)
    }

    pub fn triple_icon(&self) -> Option<TextureId> {
        self.frame_layer(FrameLayer::TripleBadge)
    }

    pub fn tribe_icon(&self, key: &str) -> Option<TextureId> {
        self.tribe_icons.get(key).map(TextureHandle::id)
    }

    #[allow(dead_code)]
    pub fn strip_art(&self, card_id: &str) -> Option<TextureId> {
        self.strips
            .get(card_id)
            .and_then(|entry| entry.texture.as_ref())
            .map(TextureHandle::id)
    }

    pub fn strip_art_or_fetch(&mut self, card_id: &str) -> Option<TextureId> {
        if let Some(entry) = self.strips.get_mut(card_id) {
            self.clock += 1;
            entry.last_used = self.clock;
            return entry.texture.as_ref().map(TextureHandle::id);
        }
        if !card_id.is_empty()
            && !self.strip_pending.contains(card_id)
            && self.strip_pending.len() < MAX_STRIP_PENDING
            && self
                .requests
                .try_send(DecodeReq::Strip(card_id.to_owned()))
                .is_ok()
        {
            self.strip_pending.insert(card_id.to_owned());
        }
        None
    }

    pub fn square_tile(&self, card_id: &str) -> Option<TextureId> {
        self.square_tiles
            .get(card_id)
            .and_then(|opt| opt.as_ref())
            .map(TextureHandle::id)
    }

    #[allow(dead_code)]
    pub fn square_tile_or_fetch(&mut self, card_id: &str) -> Option<TextureId> {
        if let Some(opt) = self.square_tiles.get(card_id) {
            return opt.as_ref().map(TextureHandle::id);
        }
        if !card_id.is_empty()
            && !self.tile_pending.contains(card_id)
            && self.tile_pending.len() < 48
            && self
                .requests
                .try_send(DecodeReq::SquareTile(card_id.to_owned()))
                .is_ok()
        {
            self.tile_pending.insert(card_id.to_owned());
        }
        None
    }

    #[allow(dead_code)]
    pub fn trim_ephemeral_textures(&mut self) {
        // Keep LRU-bounded tiny 168x34 library strips & modifier tiles across minimize so
        // switching tiers stays instant; only drop heavy full-card hover renders & portraits.
        self.hover_cards.clear();
        self.portraits.clear();
        self.tokens.clear_portraits();
    }

    fn frame_layer(&self, layer: FrameLayer) -> Option<TextureId> {
        self.frame_layers.get(&layer).map(TextureHandle::id)
    }

    #[allow(dead_code)]
    pub fn set_language(&mut self, lang: Language) {
        self.locale.store(lang.to_u8(), Ordering::Relaxed);
        self.hover_cards.clear();
        self.hover_pending.clear();
    }

    fn hover_card_tex(&mut self, card_id: &str) -> Option<(TextureId, Vec2)> {
        self.clock += 1;
        if let Some(entry) = self.hover_cards.get_mut(card_id) {
            entry.last_used = self.clock;
            return entry.texture.as_ref().map(|t| (t.id(), t.size_vec2()));
        }
        if !card_id.is_empty()
            && !self.hover_pending.contains(card_id)
            && self
                .requests
                .try_send(DecodeReq::HoverCard {
                    key: card_id.to_owned(),
                    candidates: vec![card_id.to_owned()],
                    allow_local: Language::from_u8(self.locale.load(Ordering::Relaxed))
                        == Language::En,
                    is_golden: false,
                })
                .is_ok()
        {
            self.hover_pending.insert(card_id.to_owned());
        }
        None
    }

    fn golden_hover_card_state(&mut self, card: &PoolCard) -> HoverTexState {
        if card.id.is_empty() {
            return HoverTexState::Failed;
        }
        let key = format!("{}_triple", card.id);
        self.clock += 1;
        if let Some(entry) = self.hover_cards.get_mut(&key) {
            entry.last_used = self.clock;
            return match entry.texture.as_ref() {
                Some(t) => HoverTexState::Loaded(t.id(), t.size_vec2()),
                None => HoverTexState::Failed,
            };
        }
        if !self.hover_pending.contains(&key)
            && self
                .requests
                .try_send(DecodeReq::HoverCard {
                    key: key.clone(),
                    candidates: card.golden_render_candidates(),
                    allow_local: false,
                    is_golden: true,
                })
                .is_ok()
        {
            self.hover_pending.insert(key);
        }
        HoverTexState::Pending
    }

    fn portrait_tex(&mut self, card_id: &str) -> Option<TextureId> {
        let base = base_id(card_id);
        let key = base.as_ref();
        self.clock += 1;
        if let Some(entry) = self.portraits.get_mut(key) {
            entry.last_used = self.clock;
            return entry.texture.as_ref().map(TextureHandle::id);
        }
        if !key.is_empty()
            && !self.portrait_pending.contains(key)
            && self.portrait_pending.len() < 16
            && self
                .requests
                .try_send(DecodeReq::Portrait(key.to_owned()))
                .is_ok()
        {
            self.portrait_pending.insert(key.to_owned());
        }
        None
    }

    pub fn preload_normal_hover_card(&mut self, card: &PoolCard) {
        let _ = self.hover_card_tex(&card.id);
    }

    pub fn preload_golden_hover_card(&mut self, card: &PoolCard) {
        if !card.is_spell && matches!(self.golden_hover_card_state(card), HoverTexState::Failed) {
            let _ = self.portrait_tex(&card.id);
        }
    }

    pub fn is_normal_hover_ready(&self, card_id: &str) -> bool {
        self.hover_cards
            .get(card_id)
            .is_some_and(|e| e.texture.is_some())
    }

    pub fn is_golden_hover_ready(&self, card: &PoolCard) -> bool {
        if card.is_spell || card.id.is_empty() {
            return false;
        }
        let key = format!("{}_triple", card.id);
        let Some(entry) = self.hover_cards.get(&key) else {
            return false;
        };
        if entry.texture.is_some() {
            return true;
        }
        let base = base_id(&card.id);
        self.portraits.contains_key(base.as_ref())
    }

    #[allow(dead_code)]
    pub fn preload_hover_card(&mut self, card: &PoolCard) {
        self.preload_normal_hover_card(card);
        self.preload_golden_hover_card(card);
    }

    /// Renders HDT's docked card hover preview immediately left of the right rail:
    /// - Minions: Dual side-by-side **Golden (left)** (`_triple.png`, with compositor fallback on 404) + **Normal (right)** (`8px` gap).
    /// - Spells: Single official Unity `v1/bgs/` card.
    pub fn show_dual_hover_preview(
        &mut self,
        ctx: &Context,
        rail_left_x: f32,
        anchor_y: f32,
        card: &PoolCard,
        game_rect: Rect,
    ) -> Rect {
        let rects = self.show_staged_hover_preview(
            ctx,
            rail_left_x,
            anchor_y,
            card,
            game_rect,
            1.0,
            1.0,
            false,
        );
        let mut bounds = Rect::NOTHING;
        for r in rects {
            bounds = bounds.union(r);
        }
        bounds
    }

    /// Renders normal and (optional) golden hover card previews with independent opacities and
    /// returns tight alpha-silhouette `Rect`s for `SetWindowRgn` so zero black backing shows.
    #[allow(clippy::too_many_arguments)]
    pub fn show_staged_hover_preview(
        &mut self,
        ctx: &Context,
        rail_left_x: f32,
        anchor_y: f32,
        card: &PoolCard,
        game_rect: Rect,
        normal_alpha: f32,
        golden_alpha: f32,
        _show_loading_placeholder: bool,
    ) -> Vec<Rect> {
        let normal_alpha = normal_alpha.clamp(0.0, 1.0);
        let golden_alpha = if card.is_spell {
            0.0
        } else {
            golden_alpha.clamp(0.0, 1.0)
        };
        if normal_alpha <= 0.01 && golden_alpha <= 0.01 {
            return Vec::new();
        }

        let normal_tex = self.hover_card_tex(&card.id);
        let normal_spans: Vec<[f32; 4]> = self
            .hover_cards
            .get(&card.id)
            .map(|e| e.alpha_spans.clone())
            .unwrap_or_default();

        // Hard ordering invariant: never request/show Golden before Standard is loaded.
        let show_golden = golden_alpha > 0.01 && normal_tex.is_some();
        let golden_key = format!("{}_triple", card.id);
        let golden_state = show_golden.then(|| self.golden_hover_card_state(card));
        let golden_spans: Vec<[f32; 4]> = match golden_state {
            Some(HoverTexState::Loaded(_, _)) => self
                .hover_cards
                .get(&golden_key)
                .map(|e| e.alpha_spans.clone())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let portrait_tex = matches!(golden_state, Some(HoverTexState::Failed))
            .then(|| self.portrait_tex(&card.id))
            .flatten();
        let portrait_settled = {
            let base = base_id(&card.id);
            let k = base.as_ref();
            self.portraits.contains_key(k) && !self.portrait_pending.contains(k)
        };

        let card_w = 216.0_f32;
        let normal_h = match normal_tex {
            Some((_, sz)) if sz.x > 1.0 => (card_w * (sz.y / sz.x)).clamp(270.0, 330.0),
            _ => card_w * (400.0 / 282.0),
        };
        let use_compositor_fallback = matches!(golden_state, Some(HoverTexState::Failed));
        let (golden_w, golden_h, pad_left, pad_right, pad_top, pad_bot) = if !show_golden {
            (0.0, 0.0, 0.0, 0.0, 4.0_f32, 6.0_f32)
        } else if use_compositor_fallback {
            let gw = (card_w * 0.895).round();
            let gh = gw * (650.0 / 420.0);
            let pt = if card.is_elite {
                14.0
            } else {
                (gh * 0.05).ceil()
            };
            (
                gw,
                gh,
                (gw * 0.11).ceil(),
                (gw * 0.14).ceil(),
                pt,
                (gh * 0.06).ceil(),
            )
        } else {
            let gh = match golden_state {
                Some(HoverTexState::Loaded(_, sz)) if sz.x > 1.0 => {
                    (card_w * (sz.y / sz.x)).clamp(270.0, 330.0)
                }
                _ => normal_h,
            };
            (card_w, gh, 0.0, 0.0, 4.0, 6.0)
        };

        let gap = 8.0_f32;
        let total_h = normal_h.max(golden_h) + pad_top + pad_bot;
        let max_n_x = (game_rect.right() - card_w - 8.0).max(game_rect.left() + 8.0);
        let target_n_x = (rail_left_x - card_w - 10.0).clamp(game_rect.left() + 8.0, max_n_x);
        // "Deal Out" signature motion: basic card glides 10px left from the rail; Golden slides 24px out from behind Normal.
        let n_x = target_n_x + 10.0 * (1.0 - normal_alpha);
        let y = (anchor_y - total_h * 0.5).clamp(
            game_rect.top() + 8.0,
            (game_rect.bottom() - total_h - 8.0).max(game_rect.top() + 8.0),
        );

        let p = ctx.layer_painter(egui::LayerId::new(
            Order::Tooltip,
            Id::new("hdt_dual_card_preview"),
        ));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let mut region_rects = Vec::with_capacity(160);

        let n_top = if show_golden {
            y + pad_top + (golden_h - normal_h) * 0.5
        } else {
            y + pad_top
        };
        let n_rect = Rect::from_min_size(Pos2::new(n_x, n_top), Vec2::new(card_w, normal_h));

        if show_golden {
            let target_g_x = (n_rect.left() - gap - pad_right - golden_w)
                .clamp(game_rect.left() + 8.0 + pad_left, n_rect.left());
            let g_x = target_g_x + 24.0 * (1.0 - golden_alpha);
            let g_rect =
                Rect::from_min_size(Pos2::new(g_x, y + pad_top), Vec2::new(golden_w, golden_h));
            let g_tint = Color32::from_white_alpha((golden_alpha * 255.0).round() as u8);
            match golden_state {
                Some(HoverTexState::Loaded(g_tex, _)) => {
                    p.image(g_tex, g_rect, uv, g_tint);
                    push_alpha_rects(g_rect, &golden_spans, &mut region_rects);
                }
                Some(HoverTexState::Failed) if portrait_tex.is_some() || portrait_settled => {
                    self.paint_golden_card(&p, g_rect, card, portrait_tex, golden_alpha);
                    push_alpha_rects(g_rect, &self.base_premium_spans, &mut region_rects);
                    if card.is_elite {
                        let w = g_rect.width();
                        let dw = w * 0.90;
                        let dh = dw * (295.0 / 420.0);
                        region_rects.push(Rect::from_min_size(
                            Pos2::new(
                                g_rect.left() + w * 0.22,
                                g_rect.top() - g_rect.height() * 0.045,
                            ),
                            Vec2::new(dw, dh * 0.45),
                        ));
                    }
                    if self.tier_icon(card.tier).is_some() {
                        let w = g_rect.width();
                        let tw = w * 0.280;
                        let th = tw * (134.0 / 129.0);
                        region_rects.push(Rect::from_min_size(
                            Pos2::new(
                                g_rect.left() - w * 0.054,
                                g_rect.top() + g_rect.height() * 0.008,
                            ),
                            Vec2::new(tw, th),
                        ));
                    }
                }
                _ => {}
            }
        }

        if normal_alpha > 0.01
            && let Some((tex, _)) = normal_tex
        {
            let n_tint = Color32::from_white_alpha((normal_alpha * 255.0).round() as u8);
            p.image(tex, n_rect, uv, n_tint);
            push_alpha_rects(n_rect, &normal_spans, &mut region_rects);
        }

        region_rects
    }

    fn paint_golden_card(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        card: &PoolCard,
        portrait_tex: Option<TextureId>,
        alpha: f32,
    ) {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let w = rect.width();
        let tint = Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * 255.0).round() as u8);

        // 1. Portrait art underneath Golden frame
        let art_rect = relative(rect, 0.160, 0.032, 0.71, 0.545);
        if let Some(tex) = portrait_tex {
            painter.image(tex, art_rect, uv, tint);
        } else {
            painter.add(Shape::ellipse_filled(
                art_rect.center(),
                art_rect.size() * 0.48,
                Color32::from_rgb(30, 26, 23).gamma_multiply(alpha),
            ));
        }

        // 2. Sunwell Golden Base + Trim + Elite Dragon
        if let Some(tex) = self.frame_layer(FrameLayer::BasePremium) {
            painter.image(tex, rect, uv, tint);
        }
        if let Some(tex) = self.frame_layer(FrameLayer::FramePremium) {
            painter.image(tex, relative(rect, 0.297, 0.598, 0.438, 0.402), uv, tint);
        }
        if card.is_elite
            && let Some(tex) = self.frame_layer(FrameLayer::ElitePremium)
        {
            let dw = w * 0.90;
            let dh = dw * (295.0 / 420.0);
            let dr = Rect::from_min_size(
                Pos2::new(rect.left() + w * 0.22, rect.top() - rect.height() * 0.045),
                Vec2::new(dw, dh),
            );
            painter.image(tex, dr, uv, tint);
        }

        // 3. Name ribbon + curved Belwe name
        let name_rect = relative(rect, 0.03, 0.470, 0.94, 0.150);
        if let Some(tex) = self.frame_layer(FrameLayer::NamePremium) {
            painter.image(tex, name_rect, uv, tint);
        }
        paint_curved_card_name(painter, name_rect, &card.name, alpha);

        // 4. Golden rules text
        let tribe_label = card.race_banner_label();
        let rules_rect = if tribe_label.is_some() {
            relative(rect, 0.135, 0.664, 0.73, 0.214)
        } else {
            relative(rect, 0.135, 0.664, 0.73, 0.246)
        };
        let text = if card.golden_rules.is_empty() {
            card.rules.as_str()
        } else {
            card.golden_rules.as_str()
        };
        paint_fitted_rules(
            painter,
            rules_rect,
            text,
            Color32::from_rgb(0xF5, 0xF0, 0xDE).gamma_multiply(alpha),
        );

        // 5. Top-left Tavern Tier shield
        if let Some(tex) = self.tier_icon(card.tier) {
            let tw = w * 0.280;
            let th = tw * (134.0 / 129.0);
            let tr = Rect::from_min_size(
                Pos2::new(rect.left() - w * 0.054, rect.top() + rect.height() * 0.008),
                Vec2::new(tw, th),
            );
            painter.image(tex, tr, uv, tint);
        }

        // 6. Tribe banner
        if let Some(tribe_label) = tribe_label {
            let race_box = relative(rect, 0.14, 0.894, 0.72, 0.096);
            if let Some(tex) = self.frame_layer(FrameLayer::RacePremium) {
                painter.image(tex, race_box, uv, tint);
            }
            if let Some((top_tribe, bot_tribe)) = tribe_label.split_once(" / ") {
                let line_font = hs_title(w * 0.052);
                outlined_hs_text(
                    painter,
                    Pos2::new(
                        race_box.center().x,
                        race_box.top() + race_box.height() * 0.34,
                    ),
                    top_tribe,
                    line_font.clone(),
                    tint,
                    1.0,
                    alpha,
                );
                outlined_hs_text(
                    painter,
                    Pos2::new(
                        race_box.center().x,
                        race_box.top() + race_box.height() * 0.72,
                    ),
                    bot_tribe,
                    line_font,
                    tint,
                    1.0,
                    alpha,
                );
            } else {
                outlined_hs_text(
                    painter,
                    race_box.center() + Vec2::new(0.0, 1.0),
                    &tribe_label,
                    hs_title(w * 0.068),
                    tint,
                    1.05,
                    alpha,
                );
            }
        }

        // 7. Golden Attack & Health badges (pure white numerals)
        let atk_str = card.golden_attack.to_string();
        let hp_str = card.golden_health.to_string();
        let stat_ref_w = w * 1.12;
        let stat_size = |s: &str| match s.len() {
            0..=1 => stat_ref_w * 0.212,
            2 => stat_ref_w * 0.166,
            3 => stat_ref_w * 0.126,
            _ => stat_ref_w * 0.104,
        };
        let stat_stroke = |s: &str| if s.len() <= 2 { 1.9 } else { 1.55 };

        let h = rect.height();
        let atk_cx = rect.left() + 0.085 * w;
        let atk_cy = rect.top() + 0.942 * h;
        let atk_w = w * 0.315;
        let atk_h = atk_w * (173.0 / 154.0);
        let atk_rect = Rect::from_min_size(
            Pos2::new(atk_cx - atk_w * 0.585, atk_cy - atk_h * 0.584),
            Vec2::new(atk_w, atk_h),
        );
        if let Some(tex) = self.frame_layer(FrameLayer::AttackPremium) {
            painter.image(tex, atk_rect, uv, tint);
        }
        outlined_hs_text(
            painter,
            Pos2::new(atk_cx, atk_cy + h * 0.008),
            &atk_str,
            hs_title(stat_size(&atk_str)),
            tint,
            stat_stroke(&atk_str),
            alpha,
        );

        let hp_cx = rect.left() + 0.930 * w;
        let hp_cy = rect.top() + 0.932 * h;
        let hp_w = w * 0.258;
        let hp_h = hp_w * (164.0 / 109.0);
        let hp_rect = Rect::from_min_size(
            Pos2::new(hp_cx - hp_w * 0.445, hp_cy - hp_h * 0.546),
            Vec2::new(hp_w, hp_h),
        );
        if let Some(tex) = self.frame_layer(FrameLayer::HealthPremium) {
            painter.image(tex, hp_rect, uv, tint);
        }
        outlined_hs_text(
            painter,
            Pos2::new(hp_cx, hp_cy + h * 0.014),
            &hp_str,
            hs_title(stat_size(&hp_str)),
            tint,
            stat_stroke(&hp_str),
            alpha,
        );
    }

    /// Paints an authentic Almanac/HDT 1:1.2 oval minion token for the opponent last-seen board hover.
    #[allow(dead_code)]
    pub fn paint_oval_token(&mut self, ui: &egui::Ui, rect: Rect, minion: &Minion) {
        self.paint_minion_token(ui, rect, minion);
    }

    /// Paints an authentic Almanac/HDT 1:1.2 oval minion token for the opponent last-seen board hover.
    pub fn paint_minion_token(&mut self, ui: &egui::Ui, rect: Rect, minion: &Minion) {
        let width = rect.width();
        let painter = ui.painter();
        let has = |kw: &str| minion.keywords.iter().any(|k| k == kw);
        let id = minion.card_id.as_deref().unwrap_or("");
        let golden = minion.golden == Some(true) || is_golden(id);
        let tier = minion
            .tavern_tier
            .or_else(|| self.tokens.metadata(id).and_then(|e| e.tier));

        let point = |x: f32, y: f32| rect.min + Vec2::new(rect.width() * x, rect.height() * y);
        let framed = Rect::from_min_max(rect.min, point(1.0286, 1.0));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

        // 1. Taunt
        if has("TAUNT") {
            let layer = if golden {
                Layer::TauntGolden
            } else {
                Layer::Taunt
            };
            if let Some(tex) = self.tokens.layer(layer) {
                painter.image(tex, framed, uv, Color32::WHITE);
            }
        }

        // 2. Oval portrait (aligned with framed 180x210 border artwork)
        let center = Pos2::new(
            framed.left() + framed.width() * 0.5015,
            framed.top() + framed.height() * 0.4660,
        );
        let radius = Vec2::new(framed.width() * 0.299, framed.height() * 0.346);
        let oval_rect = Rect::from_center_size(center, radius * 2.02);
        if let Some(tex) = self.portrait_tex(id) {
            painter.image(tex, oval_rect, uv, Color32::WHITE);
        } else {
            painter.add(Shape::ellipse_filled(
                center,
                radius,
                Color32::from_rgb(44, 38, 33),
            ));
        }

        // 3. Normal / Golden border
        let border = if golden { Layer::Golden } else { Layer::Normal };
        if let Some(tex) = self.tokens.layer(border) {
            painter.image(tex, framed, uv, Color32::WHITE);
        }

        // 4. Reborn, Divine Shield & Stealth
        if has("REBORN")
            && let Some(tex) = self.tokens.layer(if golden {
                Layer::RebornGolden
            } else {
                Layer::Reborn
            })
        {
            painter.image(tex, framed, uv, Color32::WHITE);
        }
        if has("DIVINE_SHIELD")
            && let Some(tex) = self.tokens.layer(Layer::Shield)
        {
            painter.image(tex, framed, uv, Color32::WHITE);
        }
        if has("STEALTH") {
            painter.add(Shape::ellipse_stroke(
                center,
                radius - Vec2::splat(1.5),
                Stroke::new(1.2, Color32::from_rgba_unmultiplied(180, 170, 220, 170)),
            ));
        }

        if has("RESILIENT") {
            paint_resilient_badge(painter, rect);
        }

        // 5. Bottom keyword icons (Poisonous / Venomous / Deathrattle / Rally)
        let mut badges = Vec::new();
        if has("POISONOUS") {
            badges.push(0u8);
        } else if has("VENOMOUS") {
            badges.push(1u8);
        }
        if has("DEATHRATTLE") {
            badges.push(2u8);
        }
        if has("BACON_RALLY") || has("RALLY") {
            badges.push(3u8);
        }
        let centers: &[f32] = match badges.len() {
            1 => &[0.50],
            2 => &[0.415, 0.585],
            3 => &[0.34, 0.50, 0.66],
            _ => &[],
        };
        for (&b, &cx) in badges.iter().zip(centers) {
            match b {
                0 => {
                    if let Some(tex) = self.frame_layer(FrameLayer::TokenPoisonous) {
                        let r = fit_contain(
                            Rect::from_center_size(
                                point(cx, 0.845),
                                Vec2::new(rect.width() * 0.16, rect.height() * 0.175),
                            ),
                            48.0 / 67.0,
                        );
                        painter.image(tex, r, uv, Color32::WHITE);
                    }
                }
                1 => {
                    if let Some(tex) = self.tokens.layer(Layer::Venomous) {
                        let r = fit_contain(
                            Rect::from_center_size(
                                point(cx, 0.855),
                                Vec2::new(rect.width() * 0.135, rect.height() * 0.155),
                            ),
                            0.65,
                        );
                        painter.image(tex, r, uv, Color32::WHITE);
                    }
                }
                2 => {
                    if let Some(tex) = self.tokens.layer(Layer::Deathrattle) {
                        let r = fit_contain(
                            Rect::from_center_size(
                                point(cx, 0.855),
                                Vec2::new(rect.width() * 0.215, rect.height() * 0.145),
                            ),
                            1.35,
                        );
                        painter.image(tex, r, uv, Color32::WHITE);
                    }
                }
                3 => {
                    if let Some(tex) = self.frame_layer(FrameLayer::TokenRally) {
                        let r = fit_contain(
                            Rect::from_center_size(
                                point(cx, 0.852),
                                Vec2::new(rect.width() * 0.25, rect.height() * 0.145),
                            ),
                            75.0 / 47.0,
                        );
                        painter.image(tex, r, uv, Color32::WHITE);
                    }
                }
                _ => {}
            }
        }

        // 6. Top tier shield
        if let Some(t @ 1..=7) = tier
            && let Some(tex) = self.tier_icon(t)
        {
            let tier_box = relative(rect, 0.357, -0.02, 0.286, 0.25);
            let tier_rect = fit_contain(tier_box, 129.0 / 134.0);
            painter.image(tex, tier_rect, uv, Color32::WHITE);
        }

        // 7. Stats (pure white Belwe numerals, aligned with Matches/Simulator)
        if minion.attack != Some(0) || minion.health != Some(0) {
            let atk = format_token_stat(minion.attack, width);
            let hp = format_token_stat(minion.health, width);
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
            outlined_hs_text(
                painter,
                point(atk_x, 0.69),
                &atk,
                hs_title(font_size),
                Color32::WHITE,
                stroke_r,
                1.0,
            );
            outlined_hs_text(
                painter,
                point(hp_x, 0.69),
                &hp,
                hs_title(font_size),
                Color32::WHITE,
                stroke_r,
                1.0,
            );
        }
    }

    #[allow(dead_code)]
    pub fn paint_circular_portrait(
        &mut self,
        painter: &egui::Painter,
        center: Pos2,
        radius: f32,
        card_id: &str,
        alpha: f32,
        border: Color32,
    ) {
        let fade = |c: Color32| c.gamma_multiply(alpha);
        painter.circle_filled(center, radius, fade(super::style::HEADER_BG));
        if let Some(tex) = self
            .tokens
            .portrait(card_id, card_id)
            .or_else(|| self.portrait_tex(card_id))
        {
            let mut mesh = egui::Mesh::with_texture(tex);
            let white = Color32::WHITE.gamma_multiply(alpha);
            let zoom = 1.38_f32;
            let uv_r = 0.5 / zoom;
            let uv_cy = 0.44_f32;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: center,
                uv: Pos2::new(0.5, uv_cy),
                color: white,
            });
            const SEGMENTS: usize = 24;
            let inner_r = (radius - 0.5).max(1.0);
            for i in 0..SEGMENTS {
                let angle = (i as f32) * std::f32::consts::TAU / (SEGMENTS as f32);
                let (sin, cos) = angle.sin_cos();
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: Pos2::new(center.x + cos * inner_r, center.y + sin * inner_r),
                    uv: Pos2::new(0.5 + cos * uv_r, uv_cy + sin * uv_r),
                    color: white,
                });
            }
            for i in 0..SEGMENTS {
                let next = if i + 1 == SEGMENTS { 1 } else { i + 2 };
                mesh.indices.push(0);
                mesh.indices.push((i + 1) as u32);
                mesh.indices.push(next as u32);
            }
            painter.add(Shape::mesh(mesh));
        }
        painter.circle_stroke(center, radius, Stroke::new(1.0, fade(border)));
    }

    pub fn paint_square_portrait(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        card_id: &str,
        alpha: f32,
        border: Color32,
    ) {
        let fade = |c: Color32| c.gamma_multiply(alpha);
        painter.rect_filled(rect, CornerRadius::ZERO, fade(super::style::HEADER_BG));
        if let Some(tex) = self
            .tokens
            .portrait(card_id, card_id)
            .or_else(|| self.portrait_tex(card_id))
        {
            let zoom = 1.28_f32;
            let half = 0.5 / zoom;
            let uv_cy = 0.44_f32;
            let uv = Rect::from_min_max(
                Pos2::new((0.5 - half).max(0.0), (uv_cy - half).max(0.0)),
                Pos2::new((0.5 + half).min(1.0), (uv_cy + half).min(1.0)),
            );
            painter.image(
                tex,
                rect.shrink(1.0),
                uv,
                Color32::WHITE.gamma_multiply(alpha),
            );
        }
        painter.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, fade(border)),
            egui::StrokeKind::Inside,
        );
    }

    pub fn paint_square_tile(&self, ui: &egui::Ui, rect: Rect, card_id: &str, border: Color32) {
        let p = ui.painter();
        p.rect_filled(
            rect,
            CornerRadius::ZERO,
            Color32::from_rgb(0x15, 0x13, 0x11),
        );
        if let Some(tex) = self.square_tile(card_id) {
            p.image(
                tex,
                rect.shrink(1.0),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        p.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
    }
}

fn resolve_overlay_assets_dir() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..4 {
            let Some(dir) = cur else { break };
            for rel in ["assets/overlay", "bg-overlay-ui/assets/overlay"] {
                let candidate = dir.join(rel);
                if candidate.join("bgs_cards.bin").exists() {
                    return Some(candidate);
                }
            }
            cur = dir.parent();
        }
    }
    for rel in ["bg-overlay-ui/assets/overlay", "assets/overlay"] {
        let candidate = PathBuf::from(rel);
        if candidate.join("bgs_cards.bin").exists() {
            return Some(candidate);
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/overlay");
    if manifest.join("bgs_cards.bin").exists() {
        return Some(manifest);
    }
    None
}

fn resolve_bgs_cache_dir() -> Option<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")?;
    if local.is_empty() {
        return None;
    }
    Some(PathBuf::from(local).join("TavernTrace").join("bgs_cache"))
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

pub(crate) fn paint_resilient_badge(painter: &egui::Painter, rect: Rect) {
    let size = (rect.width() * 0.27).clamp(9.0, 16.0);
    let badge = Rect::from_center_size(
        rect.min + Vec2::new(rect.width() * 0.78, rect.height() * 0.24),
        Vec2::splat(size),
    );
    let edge = Color32::from_rgb(0xcb, 0xd5, 0xf4);
    painter.rect(
        badge,
        2.0,
        Color32::from_rgb(0x30, 0x3a, 0x65),
        Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    painter.line_segment(
        [
            badge.left_bottom() + Vec2::new(3.0, -3.0),
            badge.right_top() + Vec2::new(-3.0, 3.0),
        ],
        Stroke::new(1.0, edge),
    );
}

fn format_token_stat(value: Option<i32>, width: f32) -> String {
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

fn alpha_trim_rgba(rgba: &RgbaImage) -> RgbaImage {
    let (w, h) = rgba.dimensions();
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0_u32;
    let mut max_y = 0_u32;
    for (x, y, px) in rgba.enumerate_pixels() {
        if px[3] > 8 {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    if min_x > max_x || min_y > max_y {
        return rgba.clone();
    }
    let tw = max_x - min_x + 1;
    let th = max_y - min_y + 1;
    if tw < 8 || th < 8 {
        return rgba.clone();
    }
    image::imageops::crop_imm(rgba, min_x, min_y, tw, th).to_image()
}

fn decode_png_rgba(bytes: &[u8]) -> Option<ColorImage> {
    let raw = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let trimmed = alpha_trim_rgba(&raw);
    let final_rgba = if trimmed.width() > 320 {
        let new_h = ((trimmed.height() as f32) * (320.0 / trimmed.width() as f32))
            .round()
            .max(1.0) as u32;
        image::imageops::resize(&trimmed, 320, new_h, FilterType::Triangle)
    } else {
        trimmed
    };
    Some(ColorImage::from_rgba_unmultiplied(
        [final_rgba.width() as usize, final_rgba.height() as usize],
        final_rgba.as_raw(),
    ))
}

fn decode_portrait_bytes(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let mut rgba = trim_white_pillarbox(&img)
        .resize_to_fill(144, 188, FilterType::Triangle)
        .to_rgba8();
    oval_mask(&mut rgba);
    Some(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

pub(crate) fn decode_prebuilt_strip(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).ok()?;
    let trimmed = trim_white_pillarbox(&img);
    let rgba = if (trimmed.width(), trimmed.height()) != (img.width(), img.height()) {
        trimmed
            .resize_to_fill(168, 34, FilterType::Triangle)
            .to_rgba8()
    } else {
        trimmed.to_rgba8()
    };
    Some(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

fn decode_banner_strip(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let trimmed = trim_white_pillarbox(&img);
    let (w, h) = (trimmed.width(), trimmed.height());
    if w == 0 || h == 0 {
        return None;
    }
    let y0 = ((h as f32) * 0.18).round() as u32;
    let crop_h = (((h as f32) * 0.34).round() as u32).clamp(1, h.saturating_sub(y0).max(1));
    let band = trimmed.crop_imm(0, y0.min(h.saturating_sub(1)), w, crop_h);
    let clean = trim_white_pillarbox(&band);
    let rgba = clean
        .resize_to_fill(168, 34, FilterType::Triangle)
        .to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

fn load_strip_from_cache(dir: Option<&Path>, id: &str) -> Option<ColorImage> {
    let base = base_id(id);
    load_cached_file(dir, &format!("port_{id}.jpg"))
        .or_else(|| {
            (base.as_ref() != id)
                .then(|| load_cached_file(dir, &format!("port_{base}.jpg")))
                .flatten()
        })
        .and_then(|bytes| decode_banner_strip(&bytes))
}

fn load_hover_card_from_cache(
    dir: Option<&Path>,
    candidates: &[String],
    lang: Language,
) -> Option<ColorImage> {
    for cand in candidates {
        let name = render_cache_filename(cand, lang);
        if let Some(bytes) = load_cached_file(dir, &name)
            && let Some(ci) = decode_png_rgba(&bytes)
        {
            return Some(ci);
        }
    }
    None
}

fn load_portrait_from_cache(dir: Option<&Path>, id: &str) -> Option<ColorImage> {
    load_cached_file(dir, &format!("port_{id}.jpg")).and_then(|bytes| decode_portrait_bytes(&bytes))
}

fn fetch_strip_from_cache_or_net(
    dir: Option<&Path>,
    id: &str,
    http: &mut Option<WinHttpSession>,
) -> Option<ColorImage> {
    if let Some(ci) = load_strip_from_cache(dir, id) {
        return Some(ci);
    }
    let base = base_id(id);
    let mut cands = vec![id];
    if base.as_ref() != id {
        cands.push(base.as_ref());
    }
    for cand in cands {
        let path = format!("/v1/256x/{cand}.jpg");
        if let Ok(bytes) = fetch_with_session(http, ART_HOST, &path)
            && let Some(ci) = decode_banner_strip(&bytes)
        {
            write_cached_file(dir, &format!("port_{cand}.jpg"), &bytes);
            return Some(ci);
        }
    }
    None
}

enum HoverFetchOutcome {
    Loaded(ColorImage),
    NotFound,
    TransientErr,
}

fn fetch_hover_card_from_cache_or_net(
    dir: Option<&Path>,
    candidates: &[String],
    lang: Language,
    http: &mut Option<WinHttpSession>,
) -> HoverFetchOutcome {
    if let Some(ci) = load_hover_card_from_cache(dir, candidates, lang) {
        return HoverFetchOutcome::Loaded(ci);
    }
    let mut saw_transient_err = false;
    for cand in candidates {
        for path in hsjson_render_paths(cand, lang) {
            match fetch_with_session(http, ART_HOST, &path) {
                Ok(bytes) => {
                    if let Some(ci) = decode_png_rgba(&bytes) {
                        let cache_lang = if path.contains("/enUS/") && lang != Language::En {
                            Language::En
                        } else {
                            lang
                        };
                        write_cached_file(dir, &render_cache_filename(cand, cache_lang), &bytes);
                        return HoverFetchOutcome::Loaded(ci);
                    }
                }
                Err(FetchErr::NotFound) => {}
                Err(FetchErr::Transport | FetchErr::TransientHttp) => {
                    saw_transient_err = true;
                }
            }
        }
    }
    if saw_transient_err {
        HoverFetchOutcome::TransientErr
    } else {
        HoverFetchOutcome::NotFound
    }
}

fn fetch_portrait_from_cache_or_net(
    dir: Option<&Path>,
    id: &str,
    http: &mut Option<WinHttpSession>,
) -> Option<ColorImage> {
    if let Some(ci) = load_portrait_from_cache(dir, id) {
        return Some(ci);
    }
    let path = format!("/v1/256x/{id}.jpg");
    if let Ok(bytes) = fetch_with_session(http, ART_HOST, &path)
        && let Some(ci) = decode_portrait_bytes(&bytes)
    {
        write_cached_file(dir, &format!("port_{id}.jpg"), &bytes);
        return Some(ci);
    }
    None
}

fn load_cached_file(dir: Option<&Path>, file_name: &str) -> Option<Vec<u8>> {
    let path = dir?.join(file_name);
    fs::read(path).ok()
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

enum FetchErr {
    NotFound,
    TransientHttp,
    Transport,
}

fn fetch_with_session(
    slot: &mut Option<WinHttpSession>,
    host: &str,
    path: &str,
) -> Result<Vec<u8>, FetchErr> {
    if slot.is_none() {
        *slot = WinHttpSession::connect(host).ok();
    }
    let Some(session) = slot.as_ref() else {
        return Err(FetchErr::Transport);
    };
    match session.get_bytes(path) {
        Ok(bytes) => Ok(bytes),
        Err(FetchErr::NotFound) => Err(FetchErr::NotFound),
        Err(FetchErr::TransientHttp) => Err(FetchErr::TransientHttp),
        Err(FetchErr::Transport) => {
            *slot = WinHttpSession::connect(host).ok();
            let Some(fresh) = slot.as_ref() else {
                return Err(FetchErr::Transport);
            };
            fresh.get_bytes(path)
        }
    }
}

#[cfg(windows)]
mod winhttp_pool {
    use super::{FetchErr, MAX_READ_BYTES};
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

    struct ReqGuard(HInternet);
    impl Drop for ReqGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    pub struct WinHttpSession {
        session: HInternet,
        conn: HInternet,
    }

    impl Drop for WinHttpSession {
        fn drop(&mut self) {
            if !self.conn.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.conn);
                }
            }
            if !self.session.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.session);
                }
            }
        }
    }

    impl WinHttpSession {
        pub fn connect(host: &str) -> Result<Self, FetchErr> {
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
                return Err(FetchErr::Transport);
            }
            unsafe {
                WinHttpSetTimeouts(session, 4000, 4000, 4000, 4000);
            }
            let conn =
                unsafe { WinHttpConnect(session, host_w.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0) };
            if conn.is_null() {
                unsafe {
                    WinHttpCloseHandle(session);
                }
                return Err(FetchErr::Transport);
            }
            Ok(Self { session, conn })
        }

        pub fn get_bytes(&self, path: &str) -> Result<Vec<u8>, FetchErr> {
            let verb_w = to_wide("GET");
            let path_w = to_wide(path);
            let req = unsafe {
                WinHttpOpenRequest(
                    self.conn,
                    verb_w.as_ptr(),
                    path_w.as_ptr(),
                    null(),
                    null(),
                    null(),
                    WINHTTP_FLAG_SECURE,
                )
            };
            if req.is_null() {
                return Err(FetchErr::Transport);
            }
            let _req = ReqGuard(req);

            if unsafe { WinHttpSendRequest(req, null(), 0, null(), 0, 0, 0) } == 0
                || unsafe { WinHttpReceiveResponse(req, null_mut()) } == 0
            {
                return Err(FetchErr::Transport);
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
                return Err(FetchErr::Transport);
            }
            if status == 404 || status == 410 {
                return Err(FetchErr::NotFound);
            }
            if status != 200 {
                return Err(FetchErr::TransientHttp);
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
                    return Err(FetchErr::Transport);
                }
                if read_len == 0 {
                    break;
                }
                let n = read_len as usize;
                if body.len().saturating_add(n) > MAX_READ_BYTES {
                    return Err(FetchErr::TransientHttp);
                }
                body.extend_from_slice(&chunk[..n]);
            }
            Ok(body)
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

#[cfg(windows)]
use winhttp_pool::WinHttpSession;

#[cfg(not(windows))]
struct WinHttpSession;
#[cfg(not(windows))]
impl WinHttpSession {
    fn connect(_host: &str) -> Result<Self, FetchErr> {
        Err(FetchErr::Transport)
    }
    fn get_bytes(&self, _path: &str) -> Result<Vec<u8>, FetchErr> {
        Err(FetchErr::Transport)
    }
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
            px[3] = (f32::from(px[3]) * fade) as u8;
        }
    }
}

fn evict_lru(map: &mut HashMap<String, CachedTex>, max_len: usize) {
    while map.len() > max_len {
        let Some(oldest) = map
            .iter()
            .min_by_key(|(_, v)| v.last_used)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        map.remove(&oldest);
    }
}

fn compute_alpha_spans(ci: &ColorImage, band_px: usize) -> Vec<[f32; 4]> {
    let [w, h] = ci.size;
    if w == 0 || h == 0 {
        return Vec::new();
    }
    const ALPHA_THRESHOLD: u8 = 220;
    let r = if w >= 8 && h >= 8 { 2usize } else { 0usize };
    let total = w * h;
    let mut h_ok = vec![false; total];
    for y in 0..h {
        let row = &ci.pixels[y * w..(y + 1) * w];
        for x in r..w.saturating_sub(r) {
            if (x - r..=x + r).all(|dx| row[dx].a() >= ALPHA_THRESHOLD) {
                h_ok[y * w + x] = true;
            }
        }
    }
    let mut eroded = vec![false; total];
    for y in r..h.saturating_sub(r) {
        for x in r..w.saturating_sub(r) {
            if (y - r..=y + r).all(|dy| h_ok[dy * w + x]) {
                eroded[y * w + x] = true;
            }
        }
    }

    let step = band_px.max(1);
    let mut raw: Vec<(usize, usize, usize, usize)> = Vec::new();
    let mut y0 = 0;
    while y0 < h {
        let y1 = (y0 + step).min(h);
        let mut x = 0;
        while x < w {
            if !(y0..y1).all(|y| eroded[y * w + x]) {
                x += 1;
                continue;
            }
            let run_x0 = x;
            x += 1;
            while x < w && (y0..y1).all(|y| eroded[y * w + x]) {
                x += 1;
            }
            let run_x1 = x;
            if run_x1 - run_x0 >= 3 {
                if let Some(prev) = raw
                    .iter_mut()
                    .rev()
                    .take_while(|r| r.3 == y0)
                    .find(|r| r.0 == run_x0 && r.2 == run_x1)
                {
                    prev.3 = y1;
                } else {
                    raw.push((run_x0, y0, run_x1, y1));
                }
            }
        }
        y0 = y1;
    }
    let wf = w as f32;
    let hf = h as f32;
    raw.into_iter()
        .map(|(x0, y0, x1, y1)| {
            [
                x0 as f32 / wf,
                y0 as f32 / hf,
                x1 as f32 / wf,
                y1 as f32 / hf,
            ]
        })
        .collect()
}

fn push_alpha_rects(rect: Rect, spans: &[[f32; 4]], out: &mut Vec<Rect>) {
    if spans.is_empty() {
        out.push(rect);
        return;
    }
    for &[u0, v0, u1, v1] in spans {
        let x0 = rect.left() + u0 * rect.width() + 1.0;
        let x1 = rect.left() + u1 * rect.width() - 1.0;
        let y0 = rect.top() + v0 * rect.height();
        let y1 = rect.top() + v1 * rect.height();
        if x1 - x0 > 0.5 && y1 - y0 > 0.5 {
            out.push(Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)));
        }
    }
}

fn relative(rect: Rect, x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(
        Pos2::new(
            rect.left() + rect.width() * x,
            rect.top() + rect.height() * y,
        ),
        Vec2::new(rect.width() * w, rect.height() * h),
    )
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

fn ribbon_wave_y_and_angle(u: f32, banner_w: f32, banner_h: f32) -> (f32, f32) {
    let phase = (u - 0.36) * 4.55;
    let y_frac = 0.480 - 0.152 * phase.sin();
    let dy_du = -0.152 * 4.55 * phase.cos();
    let angle = ((dy_du * banner_h) / banner_w.max(1.0))
        .atan()
        .clamp(-0.24, 0.20);
    (y_frac, angle)
}

fn paint_curved_card_name(painter: &egui::Painter, banner: Rect, name: &str, alpha: f32) {
    let w = banner.width();
    let fg_col = Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
    let outline_col = Color32::BLACK.gamma_multiply(alpha);
    let base_size = (w * 0.086).clamp(11.0, 17.5);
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
        (base_size * (w * 0.78 / raw_total_w)).max(9.5)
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
    let stroke_r = (font_size * 0.085).clamp(1.0, 1.5);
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
        for (ox, oy) in [
            (-1.0, 0.0),
            (1.0, 0.0),
            (0.0, -1.0),
            (0.0, 1.0),
            (-0.707, -0.707),
            (0.707, 0.707),
            (-0.707, 0.707),
            (0.707, -0.707),
        ] {
            let mut ts = TextShape::new(
                origin + Vec2::new(ox * stroke_r, oy * stroke_r),
                g.clone(),
                outline_col,
            );
            ts.angle = angle;
            painter.add(Shape::Text(ts));
        }
        let mut fg = TextShape::new(origin, g, fg_col);
        fg.angle = angle;
        painter.add(Shape::Text(fg));
        cursor += adv;
    }
}

fn append_overlay_keyword_highlights(
    job: &mut egui::text::LayoutJob,
    segment: &str,
    size: f32,
    color: Color32,
) {
    let keywords = [
        "Start of Combat:",
        "Battlecry:",
        "Deathrattle:",
        "Rally:",
        "Rally",
        "Spellcraft:",
        "Divine Shield",
        "Taunt",
        "Reborn",
        "Windfury",
        "Venomous",
        "Poisonous",
        "Blood Gems",
        "Blood Gem",
        "Discover",
        "Magnetize",
        "Magnetic",
        "Avenge",
        "Resilient",
        "Mission",
        "Activate",
        "Elemental Invocation",
        keyword_label("RESILIENT", Language::Ru),
        keyword_label("MISSION", Language::Ru),
        keyword_label("ACTIVATE", Language::Ru),
        keyword_label("ELEMENTAL_INVOCATION", Language::Ru),
    ];
    let mut rem = segment;
    while !rem.is_empty() {
        let best = keywords
            .iter()
            .filter_map(|&kw| rem.find(kw).map(|idx| (idx, kw)))
            .min_by_key(|&(idx, kw)| (idx, std::cmp::Reverse(kw.len())));
        match best {
            Some((0, kw)) => {
                job.append(
                    kw,
                    0.0,
                    egui::TextFormat::simple(hs_rules_bold(size), color),
                );
                rem = &rem[kw.len()..];
            }
            Some((idx, _)) => {
                job.append(
                    &rem[..idx],
                    0.0,
                    egui::TextFormat::simple(hs_rules(size), color),
                );
                rem = &rem[idx..];
            }
            None => {
                job.append(rem, 0.0, egui::TextFormat::simple(hs_rules(size), color));
                break;
            }
        }
    }
}

fn paint_fitted_rules(painter: &egui::Painter, rect: Rect, text: &str, color: Color32) {
    let mut size = (rect.width() * 0.086).clamp(10.5, 13.5);
    let has_explicit_bold = text.contains("<b>");
    loop {
        let mut job = egui::text::LayoutJob {
            wrap: egui::text::TextWrapping {
                max_width: rect.width(),
                ..Default::default()
            },
            halign: egui::Align::Center,
            ..Default::default()
        };
        let mut rem = text;
        let mut bold_depth: usize = 0;
        while !rem.is_empty() {
            let next_open = rem.find("<b>");
            let next_close = rem.find("</b>");
            let earliest = match (next_open, next_close) {
                (Some(o), Some(c)) => Some(if o <= c { (o, true) } else { (c, false) }),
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
                            append_overlay_keyword_highlights(&mut job, seg, size, color);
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
                        append_overlay_keyword_highlights(&mut job, rem, size, color);
                    }
                    break;
                }
            }
        }
        let galley = painter.layout_job(job);
        if galley.size().y <= rect.height() || size <= 8.5 {
            let pos = Pos2::new(rect.center().x, rect.center().y - galley.size().y * 0.5);
            painter.galley(pos, galley, color);
            break;
        }
        size -= 0.5;
    }
}

fn outlined_hs_text(
    painter: &egui::Painter,
    pos: Pos2,
    value: &str,
    font: FontId,
    fg: Color32,
    stroke_r: f32,
    alpha: f32,
) {
    let galley = painter.layout_no_wrap(value.to_owned(), font, Color32::PLACEHOLDER);
    let origin = pos - galley.size() * 0.5;
    let outline = Color32::BLACK.gamma_multiply(alpha);
    for (ox, oy) in [
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (0.7, 0.7),
        (-0.7, 0.7),
        (0.7, -0.7),
        (-0.7, -0.7),
    ] {
        painter.galley(
            origin + Vec2::new(ox * stroke_r, oy * stroke_r),
            galley.clone(),
            outline,
        );
    }
    painter.galley(origin, galley, fg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_alpha_spans_excludes_transparent_corners() {
        let mut pixels = vec![Color32::TRANSPARENT; 100 * 100];
        for y in 16..84 {
            for x in 12..88 {
                pixels[y * 100 + x] = Color32::WHITE;
            }
        }
        let ci = ColorImage {
            size: [100, 100],
            source_size: Vec2::new(100.0, 100.0),
            pixels,
        };
        let spans = compute_alpha_spans(&ci, 4);
        assert!(!spans.is_empty());
        for [u0, v0, u1, v1] in &spans {
            assert!(*v0 >= 0.16 && *v1 <= 0.84, "unexpected v span: {v0}..{v1}");
            assert!(*u0 >= 0.12 && *u1 <= 0.88, "unexpected u span: {u0}..{u1}");
        }
    }

    #[test]
    fn compute_alpha_spans_splits_concave_notches_and_excludes_soft_shadow() {
        let mut pixels = vec![Color32::TRANSPARENT; 100 * 100];
        // Soft semi-transparent outer shadow around upper region
        for y in 6..50 {
            for x in 6..94 {
                pixels[y * 100 + x] = Color32::from_rgba_unmultiplied(0, 0, 0, 120);
            }
        }
        // Two upper opaque towers separated by a concave notch around x = 44..56
        for y in 10..44 {
            for x in 12..36 {
                pixels[y * 100 + x] = Color32::WHITE;
            }
            for x in 64..88 {
                pixels[y * 100 + x] = Color32::WHITE;
            }
        }
        // Shared opaque lower body
        for y in 44..88 {
            for x in 12..88 {
                pixels[y * 100 + x] = Color32::WHITE;
            }
        }
        let ci = ColorImage {
            size: [100, 100],
            source_size: Vec2::new(100.0, 100.0),
            pixels,
        };
        let spans = compute_alpha_spans(&ci, 2);
        assert!(!spans.is_empty());

        // Soft shadow pixels (alpha = 120) must not extend spans above y=10 or past x=88
        for &[u0, v0, u1, v1] in &spans {
            assert!(v0 >= 0.10, "shadow leaked top v0={v0}");
            assert!(v1 <= 0.88, "shadow leaked bot v1={v1}");
            assert!(u0 >= 0.12 && u1 <= 0.88, "shadow leaked x {u0}..{u1}");
        }

        // Any span intersecting the upper notch region (v = 0.14..0.38) must represent one of the
        // two separate towers without bridging the concave notch center u = 0.50.
        let upper_spans: Vec<_> = spans
            .iter()
            .filter(|&&[_, v0, _, v1]| v1 > 0.14 && v0 < 0.38)
            .collect();
        assert_eq!(
            upper_spans.len(),
            2,
            "expected split upper tower spans, got {upper_spans:?} (all={spans:?})"
        );
        for &&[u0, _, u1, _] in &upper_spans {
            assert!(
                !(u0 < 0.50 && u1 > 0.50),
                "span {u0}..{u1} bridged the concave notch"
            );
        }
    }

    #[test]
    fn decode_prebuilt_strip_trims_white_right_margins() {
        let ranges: HashMap<String, [usize; 2]> =
            serde_json::from_str(STRIPS_INDEX).expect("strip index");
        let [start, end] = ranges["BG31_815"];
        let ci = decode_prebuilt_strip(&STRIPS_BYTES[start..end]).expect("strip decoded");
        assert_eq!(ci.size, [168, 34]);
        let right_white = (0..34)
            .filter(|&y| {
                let p = ci.pixels[y * 168 + 167];
                p.r() > 235 && p.g() > 235 && p.b() > 235
            })
            .count();
        assert!(
            right_white < 20,
            "right margin stayed white: {right_white}/34"
        );
    }

    #[test]
    fn net_queue_prioritizes_normal_lifo_then_golden_then_strips() {
        let mut q = NetQueue::new();
        assert!(q.push_strip("STRIP_1".into()).is_none());
        assert!(q.push_strip("STRIP_2".into()).is_none());

        assert!(
            q.push_golden(NetJob::GoldenHover("GOLD_1".into(), vec![]))
                .is_none()
        );
        assert!(q.push_golden(NetJob::Portrait("PORT_1".into())).is_none());
        assert!(
            q.push_golden(NetJob::GoldenHover("GOLD_2".into(), vec![]))
                .is_none()
        );
        // 4th golden/portrait evicts oldest (GOLD_1)
        let ev_gold = q.push_golden(NetJob::GoldenHover("GOLD_3".into(), vec![]));
        assert!(matches!(ev_gold, Some(DecodedMsg::HoverDropped(ref k)) if k == "GOLD_1"));

        assert!(q.push_normal("NORM_1".into(), vec![]).is_none());
        assert!(q.push_normal("NORM_2".into(), vec![]).is_none());
        // 3rd normal evicts oldest (NORM_1)
        let ev_norm = q.push_normal("NORM_3".into(), vec![]);
        assert!(matches!(ev_norm, Some(DecodedMsg::HoverDropped(ref k)) if k == "NORM_1"));

        // Priority 0 (Normal LIFO): NORM_3 then NORM_2
        assert!(matches!(q.pop(), Some(NetJob::NormalHover(ref k, _)) if k == "NORM_3"));
        assert!(matches!(q.pop(), Some(NetJob::NormalHover(ref k, _)) if k == "NORM_2"));
        // Priority 1 (Golden LIFO): GOLD_3, GOLD_2, PORT_1
        assert!(matches!(q.pop(), Some(NetJob::GoldenHover(ref k, _)) if k == "GOLD_3"));
        assert!(matches!(q.pop(), Some(NetJob::GoldenHover(ref k, _)) if k == "GOLD_2"));
        assert!(matches!(q.pop(), Some(NetJob::Portrait(ref id)) if id == "PORT_1"));
        // Priority 2 (Strips FIFO): STRIP_1 then STRIP_2
        assert!(matches!(q.pop(), Some(NetJob::Strip(ref id)) if id == "STRIP_1"));
        assert!(matches!(q.pop(), Some(NetJob::Strip(ref id)) if id == "STRIP_2"));
        assert!(q.pop().is_none());
    }

    #[test]
    fn registered_overlay_viewports_filter_unregistered_ids() {
        let top = egui::ViewportId::from_hash_of("test-overlay-top");
        let rail = egui::ViewportId::from_hash_of("test-overlay-rail");
        let demo = egui::ViewportId::from_hash_of("test-overlay-demo");

        set_registered_overlay_viewports(&[top, rail]);
        assert!(is_overlay_viewport_registered(top));
        assert!(is_overlay_viewport_registered(rail));
        assert!(!is_overlay_viewport_registered(demo));

        set_registered_overlay_viewports(&[]);
        assert!(!is_overlay_viewport_registered(top));
        assert!(!is_overlay_viewport_registered(rail));
    }

    #[test]
    fn decode_portrait_bytes_fills_full_oval_without_horizontal_squeeze() {
        let mut png_bytes = Vec::new();
        let src = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            112,
            112,
            image::Rgb([60, 120, 180]),
        ));
        src.write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        )
        .expect("encode test png");
        let ci = decode_portrait_bytes(&png_bytes).expect("decode portrait");
        assert_eq!(ci.size, [144, 188]);
        assert_eq!(ci.pixels[0].a(), 0);
        assert_eq!(ci.pixels[94 * 144 + 72].a(), 255);
        assert_eq!(ci.pixels[94 * 144 + 16].a(), 255);
        assert_eq!(ci.pixels[94 * 144 + 128].a(), 255);
    }

    #[test]
    fn root_companion_occlusion_suppresses_repaint_until_cleared() {
        let prev_vis = is_root_companion_visible();
        let prev_occ = set_root_companion_occluded(false);
        set_root_companion_visible(true);
        assert!(should_repaint_root_companion());

        assert!(!set_root_companion_occluded(true));
        assert!(!should_repaint_root_companion());

        assert!(set_root_companion_occluded(false));
        assert!(should_repaint_root_companion());

        set_root_companion_visible(false);
        assert!(!should_repaint_root_companion());

        set_root_companion_visible(prev_vis);
        set_root_companion_occluded(prev_occ);
    }

    #[test]
    fn all_card_type_filter_tribe_icons_decode_cleanly() {
        use super::super::pool::CardTypeFilter;
        for ct in CardTypeFilter::ALL_TRIBES.into_iter().chain([
            CardTypeFilter::All,
            CardTypeFilter::Neutral,
            CardTypeFilter::Spells,
        ]) {
            let key = ct.icon_key();
            let bytes = TRIBE_ICONS
                .iter()
                .find_map(|&(k, b)| (k == key).then_some(b))
                .unwrap_or_else(|| panic!("missing tribe icon for {ct:?} ({key})"));
            let img = image::load_from_memory(bytes)
                .unwrap_or_else(|e| panic!("failed to decode tribe icon {key}: {e}"));
            assert_eq!(img.width(), 48, "icon {key} width");
            assert_eq!(img.height(), 48, "icon {key} height");
        }
    }

    #[test]
    fn all_active_pool_cards_have_bundled_strips_and_fit_in_lru_cap() {
        let pool_json: serde_json::Value =
            serde_json::from_str(include_str!("../../assets/overlay/bg36_pool.json"))
                .expect("pool json");
        let cards = pool_json
            .as_array()
            .or_else(|| pool_json["cards"].as_array())
            .expect("pool cards array");
        let ranges: HashMap<String, [usize; 2]> =
            serde_json::from_str(STRIPS_INDEX).expect("strip index");

        assert!(
            MAX_DYNAMIC_STRIPS >= cards.len(),
            "MAX_DYNAMIC_STRIPS ({MAX_DYNAMIC_STRIPS}) must hold entire active pool ({}) without tier-switch eviction",
            cards.len()
        );
        let mut missing = Vec::new();
        for card in cards {
            let id = card["id"].as_str().expect("card id");
            if let Some(&[start, end]) = ranges.get(id) {
                assert!(
                    end > start && end <= STRIPS_BYTES.len(),
                    "bad range for {id}"
                );
            } else {
                missing.push(id.to_owned());
            }
        }
        assert!(
            missing.is_empty(),
            "active pool cards missing from strips.bin: {missing:?}"
        );
        // Spot-check Season 15 strips decode cleanly to 168x34.
        for id in ["BG37_049", "BG37_514", "BG37_330", "BG37_182"] {
            let [start, end] = ranges[id];
            let ci = decode_prebuilt_strip(&STRIPS_BYTES[start..end])
                .unwrap_or_else(|| panic!("failed to decode strip for {id}"));
            assert_eq!(ci.size, [168, 34], "strip size for {id}");
        }
    }

    #[test]
    fn strip_lru_eviction_keeps_recently_touched_entries() {
        let mut map = HashMap::new();
        map.insert(
            "tier1_a".to_owned(),
            CachedTex {
                texture: None,
                last_used: 10,
                alpha_spans: Vec::new(),
            },
        );
        map.insert(
            "tier2_b".to_owned(),
            CachedTex {
                texture: None,
                last_used: 2,
                alpha_spans: Vec::new(),
            },
        );
        map.insert(
            "tier3_c".to_owned(),
            CachedTex {
                texture: None,
                last_used: 5,
                alpha_spans: Vec::new(),
            },
        );
        evict_lru(&mut map, 2);
        assert!(map.contains_key("tier1_a"));
        assert!(map.contains_key("tier3_c"));
        assert!(!map.contains_key("tier2_b"));
    }
}
