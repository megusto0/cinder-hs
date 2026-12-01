use super::config::CinderConfig;
use crate::i18n::t;
use eframe::egui;
use serde::Deserialize;
use std::{
    cmp::Ordering,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
        mpsc::Sender,
    },
    thread,
    time::Duration,
};

pub const REPO_PAGE_URL: &str = "https://github.com/megusto0/cinder-hs";
pub const RELEASES_PAGE_URL: &str = "https://github.com/megusto0/cinder-hs/releases";
pub const ISSUES_NEW_URL: &str = "https://github.com/megusto0/cinder-hs/issues/new";
const RELEASES_API_URL: &str =
    "https://api.github.com/repos/megusto0/cinder-hs/releases?per_page=10";
const MAX_API_BYTES: usize = 512 * 1024;
const MAX_SHA_BYTES: usize = 4 * 1024;
const MAX_ZIP_BYTES: u64 = 256 * 1024 * 1024;
const STARTUP_DELAY_MS: u64 = 4_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl ParsedVersion {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().trim_start_matches('v').trim_start_matches('V');
        let no_build = trimmed.split('+').next()?;
        let (core, pre) = match no_build.split_once('-') {
            Some((c, p)) => (c, Some(p.to_owned())),
            None => (no_build, None),
        };
        let mut nums = core.split('.');
        let major = nums.next()?.parse::<u64>().ok()?;
        let minor = nums.next()?.parse::<u64>().ok()?;
        let patch = nums.next()?.parse::<u64>().ok()?;
        if nums.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl Ord for ParsedVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| compare_pre(self.pre.as_deref(), other.pre.as_deref()))
    }
}

impl PartialOrd for ParsedVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_pre(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(pa), Some(pb)) => {
            let mut ia = pa.split('.');
            let mut ib = pb.split('.');
            loop {
                match (ia.next(), ib.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(sa), Some(sb)) => {
                        let ord = match (sa.parse::<u64>(), sb.parse::<u64>()) {
                            (Ok(na), Ok(nb)) => na.cmp(&nb),
                            (Ok(_), Err(_)) => Ordering::Less,
                            (Err(_), Ok(_)) => Ordering::Greater,
                            (Err(_), Err(_)) => sa.cmp(sb),
                        };
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: ParsedVersion,
    pub html_url: String,
    pub zip_name: String,
    pub zip_url: String,
    pub sha256_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        tag: String,
        downloaded: u64,
        total: Option<u64>,
    },
    Installing {
        tag: String,
    },
    Error(String),
}

impl UpdateState {
    pub fn available_tag(&self) -> Option<&str> {
        match self {
            Self::Available(info) => Some(info.tag_name.as_str()),
            _ => None,
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking | Self::Downloading { .. } | Self::Installing { .. }
        )
    }
}

#[derive(Clone, Debug)]
pub enum UpdateEvent {
    CheckFinished(Result<Option<ReleaseInfo>, String>),
    DownloadProgress {
        tag: String,
        downloaded: u64,
        total: Option<u64>,
    },
    Installing {
        tag: String,
    },
    ReadyToRestart,
    Failed(String),
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

pub fn select_newer_release(
    json_bytes: &[u8],
    current_version: &str,
) -> Result<Option<ReleaseInfo>, String> {
    let current = ParsedVersion::parse(current_version)
        .ok_or_else(|| format!("Invalid local version `{current_version}`"))?;
    let releases: Vec<GhRelease> =
        serde_json::from_slice(json_bytes).map_err(|e| format!("Invalid release JSON: {e}"))?;

    let mut best: Option<ReleaseInfo> = None;
    for rel in releases {
        if rel.draft {
            continue;
        }
        let Some(ver) = ParsedVersion::parse(&rel.tag_name) else {
            continue;
        };
        if ver <= current {
            continue;
        }
        let zip_asset = rel
            .assets
            .iter()
            .filter(|a| a.name.to_ascii_lowercase().ends_with(".zip"))
            .max_by_key(|a| {
                let lower = a.name.to_ascii_lowercase();
                u8::from(lower.contains("win64")) * 2 + u8::from(lower.contains("cinder"))
            });
        let Some(zip) = zip_asset else {
            continue;
        };
        let expected_sha_name = format!("{}.sha256", zip.name);
        let sha256_url = rel
            .assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(&expected_sha_name))
            .map(|a| a.browser_download_url.clone());
        let info = ReleaseInfo {
            tag_name: rel.tag_name,
            version: ver,
            html_url: if rel.html_url.is_empty() {
                RELEASES_PAGE_URL.to_owned()
            } else {
                rel.html_url
            },
            zip_name: zip.name.clone(),
            zip_url: zip.browser_download_url.clone(),
            sha256_url,
        };
        if best.as_ref().is_none_or(|prev| info.version > prev.version) {
            best = Some(info);
        }
    }
    Ok(best)
}

pub fn parse_sha256_manifest(raw: &str) -> Option<String> {
    let token = raw.split_whitespace().next()?;
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

#[cfg(test)]
pub fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize_hex()
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("Failed to read archive: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Failed to hash archive: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

struct Sha256 {
    state: [u32; 8],
    len_bits: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            len_bits: 0,
            buf: [0_u8; 64],
            buf_len: 0,
        }
    }

    fn update(&mut self, data: &[u8]) {
        self.len_bits = self
            .len_bits
            .wrapping_add((data.len() as u64).wrapping_mul(8));
        let mut offset = 0;
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            offset += take;
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while offset + 64 <= data.len() {
            let block: [u8; 64] = data[offset..offset + 64].try_into().unwrap();
            self.compress(&block);
            offset += 64;
        }
        if offset < data.len() {
            let rem = data.len() - offset;
            self.buf[..rem].copy_from_slice(&data[offset..]);
            self.buf_len = rem;
        }
    }

    fn finalize_hex(mut self) -> String {
        let total_bits = self.len_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write;
            let _ = write!(&mut out, "{word:08x}");
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0_u32; 64];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (&k_i, &w_i) in Self::K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k_i)
                .wrapping_add(w_i);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (slot, delta) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *slot = slot.wrapping_add(delta);
        }
    }
}

pub fn parse_https_url(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| "Only https:// URLs are supported".to_owned())?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_owned()),
        None => (rest, "/".to_owned()),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            let port_num = p.parse::<u16>().map_err(|_| "Invalid port".to_owned())?;
            (h.to_owned(), port_num)
        }
        _ => (authority.to_owned(), 443),
    };
    if host.is_empty() {
        return Err("Missing host in URL".to_owned());
    }
    Ok((host, port, path))
}

pub fn is_allowed_external_url(url: &str) -> bool {
    let safe_chars = !url
        .chars()
        .any(|c| c.is_control() || matches!(c, '&' | '|' | '^' | '<' | '>' | '"' | ' '));
    safe_chars
        && (url == REPO_PAGE_URL || url.starts_with("https://github.com/megusto0/cinder-hs/"))
}

pub fn format_diagnostics(
    app_version: &str,
    git_sha: &str,
    region: &str,
    lang: crate::i18n::Language,
    log_status: &str,
    hs_build: Option<u32>,
    games_logged: u32,
) -> String {
    let hs_build_str = hs_build.map_or_else(|| "unknown".to_owned(), |b| b.to_string());
    format!(
        "**Describe the issue / feedback:**\n\n\n---\n**Diagnostics:**\n- Cinder: v{app_version} ({git_sha})\n- OS: {os} ({arch})\n- Region: {region} | Language: {lang_code}\n- Power.log: {log_status}\n- Hearthstone build: {hs_build_str}\n- Games logged: {games_logged}\n",
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        lang_code = match lang {
            crate::i18n::Language::En => "en",
            crate::i18n::Language::Ru => "ru",
        },
    )
}

fn percent_encode_query_value(value: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(value.len() * 2);
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

pub fn build_feedback_issue_url(diagnostics: &str) -> String {
    format!(
        "{ISSUES_NEW_URL}?body={}",
        percent_encode_query_value(diagnostics)
    )
}

pub fn open_url_in_browser(url: &str) {
    if !is_allowed_external_url(url) {
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

pub fn spawn_startup_check(ctx: egui::Context, shutdown: Arc<AtomicBool>, tx: Sender<UpdateEvent>) {
    thread::Builder::new()
        .name("cinder-update-startup".to_owned())
        .spawn(move || {
            set_current_thread_below_normal();
            let mut slept = 0_u64;
            while slept < STARTUP_DELAY_MS {
                if shutdown.load(AtomicOrdering::Relaxed) {
                    return;
                }
                thread::sleep(Duration::from_millis(250));
                slept += 250;
            }
            if shutdown.load(AtomicOrdering::Relaxed) {
                return;
            }
            let res = check_for_update_blocking();
            if !shutdown.load(AtomicOrdering::Relaxed)
                && tx.send(UpdateEvent::CheckFinished(res)).is_ok()
            {
                ctx.request_repaint();
            }
        })
        .ok();
}

pub fn spawn_manual_check(ctx: egui::Context, tx: Sender<UpdateEvent>) {
    thread::Builder::new()
        .name("cinder-update-check".to_owned())
        .spawn(move || {
            set_current_thread_below_normal();
            let res = check_for_update_blocking();
            if tx.send(UpdateEvent::CheckFinished(res)).is_ok() {
                ctx.request_repaint();
            }
        })
        .ok();
}

pub fn spawn_install_update(ctx: egui::Context, release: ReleaseInfo, tx: Sender<UpdateEvent>) {
    thread::Builder::new()
        .name("cinder-update-install".to_owned())
        .spawn(move || {
            set_current_thread_below_normal();
            match install_update_blocking(&ctx, &release, &tx) {
                Ok(()) => {
                    let _ = tx.send(UpdateEvent::ReadyToRestart);
                    ctx.request_repaint();
                }
                Err(err) => {
                    let _ = tx.send(UpdateEvent::Failed(err));
                    ctx.request_repaint();
                }
            }
        })
        .ok();
}

fn check_for_update_blocking() -> Result<Option<ReleaseInfo>, String> {
    #[cfg(windows)]
    {
        let body = winhttp::get_bytes(RELEASES_API_URL, MAX_API_BYTES, true)?;
        select_newer_release(&body, crate::APP_VERSION)
    }
    #[cfg(not(windows))]
    {
        Err("Auto-update is only supported on Windows".to_owned())
    }
}

fn install_update_blocking(
    ctx: &egui::Context,
    release: &ReleaseInfo,
    tx: &Sender<UpdateEvent>,
) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = (ctx, release, tx);
        Err("Auto-update is only supported on Windows".to_owned())
    }
    #[cfg(windows)]
    {
        let exe_path =
            std::env::current_exe().map_err(|e| format!("Failed to locate executable: {e}"))?;
        let install_dir = exe_path
            .parent()
            .ok_or_else(|| "Missing executable directory".to_owned())?;
        if is_cargo_target_dir(install_dir) {
            return Err(t(
                "Development build — download from Releases",
                "Сборка для разработки — скачайте с Releases",
            )
            .to_owned());
        }
        probe_writable_dir(install_dir)?;

        let updates_dir = CinderConfig::app_data_dir().join("updates");
        fs::create_dir_all(&updates_dir)
            .map_err(|e| format!("Failed to create updates folder: {e}"))?;
        let zip_name = sanitize_filename(&release.zip_name)?;
        let zip_path = updates_dir.join(&zip_name);
        let staging_dir = updates_dir.join("staging");
        let _ = fs::remove_dir_all(&staging_dir);
        let _ = fs::remove_file(&zip_path);

        let tag = release.tag_name.clone();
        let _ = tx.send(UpdateEvent::DownloadProgress {
            tag: tag.clone(),
            downloaded: 0,
            total: None,
        });
        ctx.request_repaint();

        winhttp::download_file(
            &release.zip_url,
            &zip_path,
            MAX_ZIP_BYTES,
            |downloaded, total| {
                let _ = tx.send(UpdateEvent::DownloadProgress {
                    tag: tag.clone(),
                    downloaded,
                    total,
                });
                ctx.request_repaint();
            },
        )?;

        if let Some(ref sha_url) = release.sha256_url {
            let sha_bytes = winhttp::get_bytes(sha_url, MAX_SHA_BYTES, false)?;
            let sha_text = std::str::from_utf8(&sha_bytes)
                .map_err(|_| "Invalid UTF-8 in SHA-256 manifest".to_owned())?;
            let expected = parse_sha256_manifest(sha_text)
                .ok_or_else(|| "Malformed SHA-256 manifest".to_owned())?;
            let actual = sha256_file(&zip_path)?;
            if actual != expected {
                let _ = fs::remove_file(&zip_path);
                return Err(t(
                    "Downloaded update failed SHA-256 verification",
                    "Проверка SHA-256 скачанного обновления не пройдена",
                )
                .to_owned());
            }
        }

        let _ = tx.send(UpdateEvent::Installing { tag });
        ctx.request_repaint();

        fs::create_dir_all(&staging_dir)
            .map_err(|e| format!("Failed to create staging folder: {e}"))?;
        extract_zip_windows(&zip_path, &staging_dir)?;
        let payload_dir = locate_payload_dir(&staging_dir)
            .ok_or_else(|| "Update archive does not contain cinder.exe".to_owned())?;

        let script_path = updates_dir.join("apply_update.ps1");
        let script = build_apply_script(
            std::process::id(),
            &payload_dir,
            install_dir,
            &exe_path,
            &staging_dir,
            &zip_path,
        );
        fs::write(&script_path, script)
            .map_err(|e| format!("Failed to write update helper script: {e}"))?;
        launch_apply_script(&script_path)?;
        Ok(())
    }
}

fn is_cargo_target_dir(dir: &Path) -> bool {
    let lower = dir.to_string_lossy().to_ascii_lowercase();
    lower.ends_with(r"\target\debug")
        || lower.ends_with(r"\target\release")
        || lower.ends_with("/target/debug")
        || lower.ends_with("/target/release")
}

fn probe_writable_dir(dir: &Path) -> Result<(), String> {
    let probe = dir.join(format!(".cinder_update_probe_{}", std::process::id()));
    File::create(&probe).map_err(|_| {
        t(
            "Install folder is read-only — download from Releases",
            "Папка установки только для чтения — скачайте с Releases",
        )
        .to_owned()
    })?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

fn sanitize_filename(name: &str) -> Result<String, String> {
    let base = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty() && !s.contains(".."))
        .ok_or_else(|| "Invalid asset filename".to_owned())?;
    Ok(base.to_owned())
}

fn locate_payload_dir(staging_dir: &Path) -> Option<PathBuf> {
    if staging_dir.join("cinder.exe").is_file() {
        return Some(staging_dir.to_path_buf());
    }
    let entries = fs::read_dir(staging_dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("cinder.exe").is_file() {
            return Some(p);
        }
    }
    None
}

#[cfg(windows)]
fn extract_zip_windows(zip_path: &Path, staging_dir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let z = ps_single_quote(&zip_path.to_string_lossy());
    let d = ps_single_quote(&staging_dir.to_string_lossy());
    let cmd = format!("Expand-Archive -LiteralPath {z} -DestinationPath {d} -Force");
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed to extract update: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Extract failed: {}", stderr.trim()));
    }
    Ok(())
}

#[cfg(windows)]
fn launch_apply_script(script_path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(script_path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Failed to launch update helper: {e}"))?;
    Ok(())
}

fn ps_single_quote(raw: &str) -> String {
    format!("'{}'", raw.replace('\'', "''"))
}

fn build_apply_script(
    pid: u32,
    payload_dir: &Path,
    install_dir: &Path,
    exe_path: &Path,
    staging_dir: &Path,
    zip_path: &Path,
) -> String {
    let payload_q = ps_single_quote(&payload_dir.to_string_lossy());
    let install_q = ps_single_quote(&install_dir.to_string_lossy());
    let exe_q = ps_single_quote(&exe_path.to_string_lossy());
    let staging_q = ps_single_quote(&staging_dir.to_string_lossy());
    let zip_q = ps_single_quote(&zip_path.to_string_lossy());
    format!(
        r#"$ErrorActionPreference = 'Stop'
$pidToWait = {pid}
Wait-Process -Id $pidToWait -Timeout 15 -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 250

$payload = {payload_q}
$install = {install_q}
$exe = {exe_q}
$staging = {staging_q}
$zip = {zip_q}

$files = Get-ChildItem -LiteralPath $payload -Recurse -File -Force
foreach ($f in $files) {{
    $rel = $f.FullName.Substring($payload.Length + 1)
    $dst = Join-Path $install $rel
    $dstDir = Split-Path -Parent $dst
    if (!(Test-Path -LiteralPath $dstDir)) {{
        [IO.Directory]::CreateDirectory($dstDir) | Out-Null
    }}
    for ($i = 0; $i -lt 12; $i++) {{
        try {{
            Copy-Item -LiteralPath $f.FullName -Destination $dst -Force
            break
        }} catch {{
            if ($i -eq 11) {{ throw }}
            Start-Sleep -Milliseconds 250
        }}
    }}
}}

Remove-Item -LiteralPath $staging -Recurse -Force -ErrorAction SilentlyContinue
Remove-Item -LiteralPath $zip -Force -ErrorAction SilentlyContinue
Start-Process -FilePath $exe -WorkingDirectory $install
Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue
"#
    )
}

pub(crate) fn post_json(url: &str, body: &[u8], token: Option<&str>) -> Result<u32, String> {
    #[cfg(windows)]
    {
        winhttp::post_json(url, body, token)
    }
    #[cfg(not(windows))]
    {
        let _ = (url, body, token);
        Err("HTTPS POST is only supported on Windows".to_owned())
    }
}

fn set_current_thread_below_normal() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    }
}

#[cfg(windows)]
mod winhttp {
    use super::parse_https_url;
    use core::ffi::c_void;
    use std::{
        fs::File,
        io::Write,
        path::Path,
        ptr::{null, null_mut},
    };

    type HInternet = *mut c_void;

    const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const PROGRESS_STEP_BYTES: u64 = 256 * 1024;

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
        fn GetLastError() -> u32;
    }

    struct HandleGuard(HInternet);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn last_err(ctx: &str) -> String {
        let code = unsafe { GetLastError() };
        format!("{ctx} (WinHTTP {code})")
    }

    struct OpenRequest {
        _session: HandleGuard,
        _conn: HandleGuard,
        req: HandleGuard,
        content_length: Option<u64>,
    }

    fn open_request(
        method: &str,
        url: &str,
        extra_headers: Option<&str>,
        body: Option<&[u8]>,
    ) -> Result<(OpenRequest, u32), String> {
        let (host, port, path) = parse_https_url(url)?;
        let body_len = match body {
            Some(bytes) => u32::try_from(bytes.len())
                .map_err(|_| "Request payload exceeds 4 GiB limit".to_owned())?,
            None => 0,
        };
        let agent_w = to_wide(&format!("cinder/{}", crate::APP_VERSION));
        let host_w = to_wide(&host);
        let verb_w = to_wide(method);
        let path_w = to_wide(&path);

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
            return Err(last_err("WinHttpOpen failed"));
        }
        let session_guard = HandleGuard(session);
        unsafe {
            WinHttpSetTimeouts(session_guard.0, 5_000, 5_000, 10_000, 15_000);
        }

        let conn = unsafe { WinHttpConnect(session_guard.0, host_w.as_ptr(), port, 0) };
        if conn.is_null() {
            return Err(last_err("Connection failed"));
        }
        let conn_guard = HandleGuard(conn);

        let req = unsafe {
            WinHttpOpenRequest(
                conn_guard.0,
                verb_w.as_ptr(),
                path_w.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            )
        };
        if req.is_null() {
            return Err(last_err("Request setup failed"));
        }
        let req_guard = HandleGuard(req);

        let headers_w = extra_headers.map(to_wide);
        let (hdr_ptr, hdr_len) = match headers_w.as_ref() {
            Some(w) => (w.as_ptr(), (w.len() - 1) as u32),
            None => (null(), 0),
        };
        let body_ptr = body
            .filter(|b| !b.is_empty())
            .map_or(null(), |b| b.as_ptr().cast());
        if unsafe {
            WinHttpSendRequest(
                req_guard.0,
                hdr_ptr,
                hdr_len,
                body_ptr,
                body_len,
                body_len,
                0,
            )
        } == 0
        {
            return Err(last_err("Network request failed"));
        }
        if unsafe { WinHttpReceiveResponse(req_guard.0, null_mut()) } == 0 {
            return Err(last_err("No response from server"));
        }

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        if unsafe {
            WinHttpQueryHeaders(
                req_guard.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &raw mut status_len,
                null_mut(),
            )
        } == 0
        {
            return Err(last_err("Failed to read HTTP status"));
        }

        let mut total_num: u32 = 0;
        let mut total_len = std::mem::size_of::<u32>() as u32;
        let content_length = unsafe {
            WinHttpQueryHeaders(
                req_guard.0,
                WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut total_num).cast(),
                &raw mut total_len,
                null_mut(),
            )
        };
        let content_length = (content_length != 0 && total_num > 0).then_some(u64::from(total_num));

        Ok((
            OpenRequest {
                _session: session_guard,
                _conn: conn_guard,
                req: req_guard,
                content_length,
            },
            status,
        ))
    }

    fn open_get(url: &str, accept_github_json: bool) -> Result<OpenRequest, String> {
        let extra = accept_github_json.then_some("Accept: application/vnd.github+json\r\n");
        let (open, status) = open_request("GET", url, extra, None)?;
        if status != 200 {
            return Err(format!("GitHub returned HTTP {status}"));
        }
        Ok(open)
    }

    pub(crate) fn post_json(url: &str, body: &[u8], token: Option<&str>) -> Result<u32, String> {
        let mut headers =
            String::from("Content-Type: application/json\r\nAccept: application/json\r\n");
        if let Some(tok) = token.map(str::trim).filter(|t| !t.is_empty()) {
            if tok.contains(['\r', '\n']) {
                return Err("Invalid token header characters".to_owned());
            }
            headers.push_str("X-Cinder-Token: ");
            headers.push_str(tok);
            headers.push_str("\r\n");
        }
        let (_open, status) = open_request("POST", url, Some(&headers), Some(body))?;
        if (200..300).contains(&status) {
            Ok(status)
        } else {
            Err(format!("Server returned HTTP {status}"))
        }
    }

    pub fn get_bytes(
        url: &str,
        max_bytes: usize,
        accept_github_json: bool,
    ) -> Result<Vec<u8>, String> {
        let open = open_get(url, accept_github_json)?;
        let mut body = Vec::new();
        let mut chunk = [0_u8; 16 * 1024];
        loop {
            let mut read_len: u32 = 0;
            if unsafe {
                WinHttpReadData(
                    open.req.0,
                    chunk.as_mut_ptr().cast(),
                    chunk.len() as u32,
                    &raw mut read_len,
                )
            } == 0
            {
                return Err(last_err("Failed reading response"));
            }
            if read_len == 0 {
                break;
            }
            let n = read_len as usize;
            if body.len().saturating_add(n) > max_bytes {
                return Err("Response exceeded size limit".to_owned());
            }
            body.extend_from_slice(&chunk[..n]);
        }
        Ok(body)
    }

    pub fn download_file(
        url: &str,
        dest: &Path,
        max_bytes: u64,
        mut on_progress: impl FnMut(u64, Option<u64>),
    ) -> Result<(), String> {
        let open = open_get(url, false)?;
        let total = open.content_length;
        if let Some(t) = total
            && t > max_bytes
        {
            return Err("Update archive exceeds maximum allowed size".to_owned());
        }
        let mut file =
            File::create(dest).map_err(|e| format!("Failed creating download file: {e}"))?;
        let mut downloaded = 0_u64;
        let mut last_reported = 0_u64;
        let mut chunk = [0_u8; 64 * 1024];
        loop {
            let mut read_len: u32 = 0;
            if unsafe {
                WinHttpReadData(
                    open.req.0,
                    chunk.as_mut_ptr().cast(),
                    chunk.len() as u32,
                    &raw mut read_len,
                )
            } == 0
            {
                return Err(last_err("Download interrupted"));
            }
            if read_len == 0 {
                break;
            }
            let n = u64::from(read_len);
            downloaded = downloaded.saturating_add(n);
            if downloaded > max_bytes {
                return Err("Downloaded file exceeded maximum allowed size".to_owned());
            }
            file.write_all(&chunk[..read_len as usize])
                .map_err(|e| format!("Failed writing update file: {e}"))?;
            if downloaded.saturating_sub(last_reported) >= PROGRESS_STEP_BYTES {
                last_reported = downloaded;
                on_progress(downloaded, total);
            }
        }
        file.flush()
            .map_err(|e| format!("Failed flushing update file: {e}"))?;
        on_progress(downloaded, total.or(Some(downloaded)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsed_version_orders_prereleases_and_stable() {
        let v_b1 = ParsedVersion::parse("v0.1.0-beta.1").unwrap();
        let v_b2 = ParsedVersion::parse("v0.1.0-beta.2").unwrap();
        let v_b10 = ParsedVersion::parse("v0.1.0-beta.10").unwrap();
        let v_stable = ParsedVersion::parse("v0.1.0").unwrap();
        let v_next = ParsedVersion::parse("0.1.1").unwrap();

        assert!(v_b1 < v_b2);
        assert!(v_b2 < v_b10);
        assert!(v_b10 < v_stable);
        assert!(v_stable < v_next);
        assert_eq!(ParsedVersion::parse("0.1.0-beta.1").unwrap(), v_b1);
    }

    #[test]
    fn select_newer_release_picks_highest_non_draft_with_zip_and_sha() {
        let json = br#"[
            {
                "tag_name": "v0.1.0-beta.3",
                "draft": true,
                "html_url": "https://github.com/megusto0/cinder-hs/releases/tag/v0.1.0-beta.3",
                "assets": [{"name": "cinder-v0.1.0-beta.3-win64.zip", "browser_download_url": "https://github.com/draft.zip"}]
            },
            {
                "tag_name": "v0.1.0-beta.2",
                "draft": false,
                "html_url": "https://github.com/megusto0/cinder-hs/releases/tag/v0.1.0-beta.2",
                "assets": [
                    {"name": "cinder-v0.1.0-beta.2-win64.zip", "browser_download_url": "https://github.com/b2.zip"},
                    {"name": "cinder-v0.1.0-beta.2-win64.zip.sha256", "browser_download_url": "https://github.com/b2.zip.sha256"}
                ]
            },
            {
                "tag_name": "v0.1.0-beta.1",
                "draft": false,
                "html_url": "https://github.com/megusto0/cinder-hs/releases/tag/v0.1.0-beta.1",
                "assets": [{"name": "cinder-v0.1.0-beta.1-win64.zip", "browser_download_url": "https://github.com/b1.zip"}]
            }
        ]"#;

        let picked = select_newer_release(json, "0.1.0-beta.1")
            .unwrap()
            .expect("expected beta.2 update");
        assert_eq!(picked.tag_name, "v0.1.0-beta.2");
        assert_eq!(picked.zip_url, "https://github.com/b2.zip");
        assert_eq!(
            picked.sha256_url.as_deref(),
            Some("https://github.com/b2.zip.sha256")
        );

        assert!(
            select_newer_release(json, "0.1.0-beta.2")
                .unwrap()
                .is_none()
        );
        assert!(select_newer_release(json, "0.1.0").unwrap().is_none());
    }

    #[test]
    fn sha256_matches_nist_vectors_and_parses_manifest() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            parse_sha256_manifest(
                "0577A968F7F34CD6068D711F6B88251F53D8E0DEF6A2F74EE6C1C49629D7CF38  cinder-v0.1.0-beta.1-win64.zip\n"
            )
            .as_deref(),
            Some("0577a968f7f34cd6068d711f6b88251f53d8e0def6a2f74ee6c1c49629d7cf38")
        );
        assert!(parse_sha256_manifest("not-a-hash").is_none());
    }

    #[test]
    fn parse_https_url_validates_scheme_and_splits_host_port_path() {
        assert!(parse_https_url("http://github.com/x").is_err());
        assert_eq!(
            parse_https_url("https://api.github.com/repos/megusto0/cinder-hs/releases").unwrap(),
            (
                "api.github.com".to_owned(),
                443,
                "/repos/megusto0/cinder-hs/releases".to_owned()
            )
        );
    }

    #[test]
    fn external_url_allowlist_permits_repo_and_releases_only() {
        assert!(is_allowed_external_url(REPO_PAGE_URL));
        assert!(is_allowed_external_url(RELEASES_PAGE_URL));
        assert!(is_allowed_external_url(
            "https://github.com/megusto0/cinder-hs/releases/tag/v0.1.0-beta.2"
        ));
        assert!(!is_allowed_external_url(
            "https://github.com/megusto0/cinder-hs-evil"
        ));
        assert!(!is_allowed_external_url("https://example.com"));
        assert!(!is_allowed_external_url(
            "https://github.com/megusto0/cinder-hs&calc.exe"
        ));
        assert!(!is_allowed_external_url(
            "https://github.com/megusto0/cinder-hs foo"
        ));
    }

    #[test]
    fn feedback_issue_url_percent_encodes_diagnostics_and_passes_allowlist() {
        let diag = format_diagnostics(
            "0.1.0",
            "abc1234",
            "EU",
            crate::i18n::Language::Ru,
            "Active match & \"quoted\" | test^line\nnext",
            Some(236_603),
            12,
        );
        let url = build_feedback_issue_url(&diag);
        assert!(url.starts_with(ISSUES_NEW_URL));
        assert!(is_allowed_external_url(&url));
        assert!(url.contains("%26"));
        assert!(url.contains("%7C"));
        assert!(url.contains("%5E"));
        assert!(url.contains("%22"));
        assert!(url.contains("236603"));
    }
}
