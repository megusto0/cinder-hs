use eframe::egui::{self, ColorImage, Context, TextureHandle, TextureId};
use image::{ImageReader, RgbaImage, imageops::FilterType};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::BufReader,
    path::Path,
    path::PathBuf,
    sync::{
        OnceLock,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
};

const MAX_PORTRAITS: usize = 64;
const MAX_PENDING: usize = 32;
const PORTRAIT_BYTES: &[u8] = include_bytes!("../../assets/tokens/portraits.bin");
const PORTRAIT_INDEX: &str = include_str!("../../assets/tokens/portraits.json");

macro_rules! texture_layers {
    ($($name:ident => $file:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Hash, PartialEq, Eq)]
        pub enum Layer { $($name),+ }
        const LAYERS: &[(Layer, &[u8])] = &[$(
            (Layer::$name, include_bytes!(concat!("../../assets/tokens/", $file, ".png"))),
        )+];
    };
}

texture_layers!(
    Normal => "minion-border", Golden => "minion-border-golden",
    Taunt => "minion-taunt", TauntGolden => "minion-taunt-golden",
    Reborn => "minion-reborn", RebornGolden => "minion-reborn-golden",
    Shield => "minion-divine-shield", Venomous => "minion-venomous",
    Deathrattle => "minion-deathrattle",
    Tier1 => "tier-1", Tier2 => "tier-2", Tier3 => "tier-3", Tier4 => "tier-4",
    Tier5 => "tier-5", Tier6 => "tier-6", Tier7 => "tier-7",
);

pub const TIERS: [Layer; 7] = [
    Layer::Tier1,
    Layer::Tier2,
    Layer::Tier3,
    Layer::Tier4,
    Layer::Tier5,
    Layer::Tier6,
    Layer::Tier7,
];

#[derive(Deserialize)]
pub struct Entry {
    pub name: String,
    pub tier: Option<u8>,
    portrait: Option<[usize; 2]>,
}

struct PortraitIndex {
    entries: HashMap<String, Entry>,
    by_name: HashMap<String, [usize; 2]>,
}

static BUNDLED_INDEX: OnceLock<PortraitIndex> = OnceLock::new();

impl PortraitIndex {
    // Called by the decode workers. Metadata readers use OnceLock::get.
    fn bundled() -> &'static Self {
        BUNDLED_INDEX.get_or_init(|| {
            let entries: HashMap<String, Entry> =
                serde_json::from_str(PORTRAIT_INDEX).expect("bundled portrait index");
            let mut by_name = HashMap::new();
            // In the event of a collision, use the first regular variant consistently.
            let mut variants: Vec<_> = entries.iter().collect();
            variants.sort_unstable_by_key(|(id, _)| (is_golden(id), *id));
            for (_, entry) in variants {
                if let Some(range) = entry.portrait {
                    by_name.entry(normalized_name(&entry.name)).or_insert(range);
                }
            }
            Self { entries, by_name }
        })
    }

    fn range(&self, id: &str, base: &str) -> Option<[usize; 2]> {
        self.entries
            .get(id)
            .and_then(|entry| entry.portrait)
            .or_else(|| self.entries.get(base).and_then(|entry| entry.portrait))
    }
}

struct Request {
    id: String,
    base_id: String,
    name: String,
}

enum Decoded {
    Static(Layer, ColorImage),
    Portrait(String, Option<ColorImage>),
}

#[derive(Default)]
struct Portrait {
    texture: Option<TextureHandle>,
    last_used: u64,
}

pub struct AssetCache {
    requests: SyncSender<Request>,
    decoded: Receiver<Decoded>,
    pending: HashSet<String>,
    chrome: HashMap<Layer, TextureHandle>,
    portraits: HashMap<String, Portrait>,
    clock: u64,
}

impl AssetCache {
    pub fn new(ctx: Context, local_art: Option<PathBuf>) -> Self {
        let (requests, incoming) = sync_channel::<Request>(MAX_PENDING);
        let (ready, decoded) = sync_channel(MAX_PENDING);
        thread::spawn(move || {
            let publish = |image| {
                let sent = ready.send(image).is_ok();
                if sent {
                    ctx.request_repaint();
                }
                sent
            };
            let index = PortraitIndex::bundled();
            ctx.request_repaint();
            for &(layer, bytes) in LAYERS {
                if let Ok(image) =
                    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                    && !publish(Decoded::Static(layer, color_image(image.to_rgba8())))
                {
                    return;
                }
            }
            for request in incoming {
                let pixels = local_art
                    .as_deref()
                    .and_then(|root| local_portrait(root, &request.id, &request.base_id))
                    .or_else(|| {
                        let [start, end] =
                            index.range(&request.id, &request.base_id).or_else(|| {
                                index.by_name.get(&normalized_name(&request.name)).copied()
                            })?;
                        let bytes = PORTRAIT_BYTES.get(start..end)?;
                        image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).ok()
                    })
                    .map(|image| {
                        let mut pixels = trim_white_pillarbox(&image)
                            .resize_to_fill(112, 112, FilterType::Triangle)
                            .to_rgba8();
                        oval_mask(&mut pixels);
                        color_image(pixels)
                    });
                if !publish(Decoded::Portrait(request.id, pixels)) {
                    return;
                }
            }
        });
        Self {
            requests,
            decoded,
            pending: HashSet::new(),
            chrome: HashMap::new(),
            portraits: HashMap::new(),
            clock: 0,
        }
    }

    pub fn metadata(&self, id: &str) -> Option<&Entry> {
        let entries = &BUNDLED_INDEX.get()?.entries;
        entries
            .get(id)
            .or_else(|| entries.get(base_id(id).as_ref()))
    }

    pub fn poll(&mut self, ctx: &Context) {
        while let Ok(decoded) = self.decoded.try_recv() {
            match decoded {
                Decoded::Static(layer, pixels) => {
                    self.chrome.insert(
                        layer,
                        ctx.load_texture("token layer", pixels, egui::TextureOptions::LINEAR),
                    );
                }
                Decoded::Portrait(id, pixels) => {
                    self.pending.remove(&id);
                    let texture = pixels
                        .map(|image| ctx.load_texture(&id, image, egui::TextureOptions::LINEAR));
                    self.portraits.insert(
                        id,
                        Portrait {
                            texture,
                            last_used: self.clock,
                        },
                    );
                }
            }
        }
        while self.portraits.len() > MAX_PORTRAITS {
            let oldest = self
                .portraits
                .iter()
                .min_by_key(|(_, value)| value.last_used)
                .map(|(id, _)| id.clone())
                .unwrap();
            self.portraits.remove(&oldest);
        }
    }

    pub fn layer(&self, layer: Layer) -> Option<TextureId> {
        self.chrome.get(&layer).map(TextureHandle::id)
    }

    #[allow(dead_code)]
    pub fn clear_portraits(&mut self) {
        self.portraits.clear();
    }

    pub fn portrait(&mut self, id: &str, name: &str) -> Option<TextureId> {
        self.clock += 1;
        if let Some(value) = self.portraits.get_mut(id) {
            value.last_used = self.clock;
            return value.texture.as_ref().map(TextureHandle::id);
        }
        if self.pending.len() < MAX_PENDING
            && valid_card_id(id)
            && !self.pending.contains(id)
            && self
                .requests
                .try_send(Request {
                    id: id.into(),
                    base_id: base_id(id).into_owned(),
                    name: name.to_owned(),
                })
                .is_ok()
        {
            self.pending.insert(id.into());
        }
        None
    }
}

// Used by the overlay decoder for local fallback before network fetches.
#[allow(dead_code)]
pub fn bundled_portrait_bytes(id: &str) -> Option<&'static [u8]> {
    if !valid_card_id(id) {
        return None;
    }
    let [start, end] = PortraitIndex::bundled().range(id, base_id(id).as_ref())?;
    PORTRAIT_BYTES.get(start..end)
}

pub fn is_golden(id: &str) -> bool {
    id.ends_with("_G") || id.ends_with("_Gt") || id.starts_with("TB_BaconUps_")
}

pub fn base_id(id: &str) -> std::borrow::Cow<'_, str> {
    if let Some(base) = id.strip_suffix("_Gt") {
        return format!("{base}t").into();
    }
    id.strip_suffix("_G").unwrap_or(id).into()
}

fn normalized_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn valid_card_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 96 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn local_portrait(root: &Path, id: &str, base: &str) -> Option<image::DynamicImage> {
    let ids = [Some(id), (base != id).then_some(base)];
    for id in ids.into_iter().flatten() {
        for extension in ["png", "jpg", "jpeg"] {
            let path = root.join(format!("{id}.{extension}"));
            let Ok(file) = File::open(path) else { continue };
            if file
                .metadata()
                .ok()
                .is_none_or(|metadata| !metadata.is_file() || metadata.len() > 4_194_304)
            {
                continue;
            }
            let Ok(mut reader) = ImageReader::new(BufReader::new(file)).with_guessed_format()
            else {
                continue;
            };
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(1024);
            limits.max_image_height = Some(1024);
            limits.max_alloc = Some(16 * 1024 * 1024);
            reader.limits(limits);
            if let Ok(image) = reader.decode() {
                return Some(image);
            }
        }
    }
    None
}

pub fn trim_white_pillarbox(img: &image::DynamicImage) -> image::DynamicImage {
    let rgb = img.to_rgb8();
    let (w, h) = rgb.dimensions();
    if w < 16 || h < 16 {
        return img.clone();
    }
    let is_white = |p: &image::Rgb<u8>| p[0] > 228 && p[1] > 228 && p[2] > 228;
    let col_white = |x: u32| -> bool {
        let count = (0..h).filter(|&y| is_white(rgb.get_pixel(x, y))).count();
        count * 100 >= (h as usize) * 76
    };
    let row_white = |y: u32| -> bool {
        let count = (0..w).filter(|&x| is_white(rgb.get_pixel(x, y))).count();
        count * 100 >= (w as usize) * 76
    };

    let mut lx = 0_u32;
    while lx < w / 3 && col_white(lx) {
        lx += 1;
    }
    let mut rx = w - 1;
    while rx > (w * 2) / 3 && col_white(rx) {
        rx -= 1;
    }
    let mut ty = 0_u32;
    while ty < h / 4 && row_white(ty) {
        ty += 1;
    }
    let mut by = h - 1;
    while by > (h * 3) / 4 && row_white(by) {
        by -= 1;
    }

    if lx == 0 && rx == w - 1 && ty == 0 && by == h - 1 {
        return img.clone();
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

    if rx <= lx || by <= ty {
        return img.clone();
    }
    let nw = rx - lx + 1;
    let nh = by - ty + 1;
    if nw >= (w * 45) / 100 && nh >= (h * 45) / 100 {
        img.crop_imm(lx, ty, nw, nh)
    } else {
        img.clone()
    }
}

fn color_image(pixels: RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied(
        [pixels.width() as usize, pixels.height() as usize],
        pixels.as_raw(),
    )
}

fn oval_mask(pixels: &mut RgbaImage) {
    let width = pixels.width() as f32;
    let height = pixels.height() as f32;
    for (x, y, rgba) in pixels.enumerate_pixels_mut() {
        // Match the crop in the supplied .bgm-portrait style.
        let x = ((x as f32 + 0.5) / width - 0.51) / 0.35;
        let y = ((y as f32 + 0.5) / height - 0.50) / 0.46;
        let alpha = ((1.0 - x.hypot(y)) * width * 0.35 + 0.5).clamp(0.0, 1.0);
        rgba[3] = (alpha * f32::from(rgba[3])).round() as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn mark_offline_mask_with_transparency() {
        let mut pixels = RgbaImage::from_pixel(112, 112, image::Rgba([1, 2, 3, 255]));
        oval_mask(&mut pixels);
        assert_eq!(pixels.get_pixel(0, 0).0[3], 0);
        assert_eq!(pixels.get_pixel(56, 56).0[3], 255);
        assert!(pixels.pixels().any(|rgba| (1..255).contains(&rgba[3])));
    }

    #[test]
    fn offline_layers_and_portraits_decode() {
        for &(_, bytes) in LAYERS {
            assert!(image::load_from_memory(bytes).is_ok());
        }
        let entries: HashMap<String, Entry> = serde_json::from_str(PORTRAIT_INDEX).unwrap();
        for [start, end] in entries
            .values()
            .filter_map(|item| item.portrait)
            .collect::<HashSet<_>>()
        {
            let bytes = PORTRAIT_BYTES.get(start..end).unwrap();
            assert_eq!(
                ImageReader::new(Cursor::new(bytes))
                    .with_guessed_format()
                    .unwrap()
                    .into_dimensions()
                    .unwrap(),
                (112, 112)
            );
        }
    }

    #[test]
    fn trim_white_pillarbox_strips_side_bars_and_preserves_artwork() {
        let mut rgb = image::RgbImage::from_pixel(112, 112, image::Rgb([40, 80, 120]));
        for y in 0..112 {
            for x in 0..14 {
                rgb.put_pixel(x, y, image::Rgb([255, 255, 255]));
            }
            for x in 98..112 {
                rgb.put_pixel(x, y, image::Rgb([250, 250, 250]));
            }
        }
        let img = image::DynamicImage::ImageRgb8(rgb);
        let trimmed = trim_white_pillarbox(&img);
        assert_eq!((trimmed.width(), trimmed.height()), (80, 112));

        let clean_rgb = image::RgbImage::from_pixel(112, 112, image::Rgb([40, 80, 120]));
        let untrimmed = trim_white_pillarbox(&image::DynamicImage::ImageRgb8(clean_rgb));
        assert_eq!((untrimmed.width(), untrimmed.height()), (112, 112));
    }
}
