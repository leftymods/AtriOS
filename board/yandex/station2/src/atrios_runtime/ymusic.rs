use std::fs;
use std::os::unix::net::UnixDatagram;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub(crate) fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(|_| now_unix_i64() * 1000)
}

static STATUS_SEQ: AtomicU64 = AtomicU64::new(0);

use crate::https::{request_bytes, request_json};
use crate::json::{obj, Json};
use crate::sys::{atomic_write_bytes, now_unix_i64, signal, SIGINT, SIGTERM};

pub(crate) const SIGSTOP_NUM: i32 = 19;
pub(crate) const SIGCONT_NUM: i32 = 18;

pub const YMUSIC_CONFIG_FILE: &str = "/var/lib/atrios/ymusic.json";
pub const YMUSIC_STATUS_FILE: &str = "/var/run/atrios/ymusic_status.json";
pub const YMUSIC_CMD_SOCK: &str = "/var/run/atrios/ymusic.sock";

const QUALITY_FILE: &str = "/var/lib/atrios/ymusic-quality";

#[derive(Clone, Copy)]
enum MusicQuality {
    Economy,
    Balanced,
    High,
}

impl MusicQuality {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "economy" => Some(Self::Economy),
            "balanced" => Some(Self::Balanced),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    fn load() -> Self {
        fs::read_to_string(QUALITY_FILE).ok()
            .and_then(|value| Self::parse(value.trim()))
            .unwrap_or(Self::Balanced)
    }

    fn id(self) -> &'static str {
        match self {
            Self::Economy => "economy",
            Self::Balanced => "balanced",
            Self::High => "high",
        }
    }

    fn mp3_rating(self, bitrate: i64) -> i64 {
        match self {
            Self::Economy if bitrate > 0 => 1000 - bitrate.min(998),
            Self::Economy => 1,
            Self::Balanced => match bitrate { 192 => 100, 128 => 90, 320 => 80, _ => 70 },
            Self::High => 1 + bitrate.clamp(0, 999),
        }
    }

    fn cache_key(self, track_id: &str) -> String {
        format!("{}:{track_id}", self.id())
    }

    fn approx_bitrate_kbps(self) -> i64 {
        match self {
            Self::Economy => 128,
            Self::Balanced => 192,
            Self::High => 320,
        }
    }
}

pub fn music_quality() -> &'static str {
    MusicQuality::load().id()
}

pub fn set_music_quality(value: &str) -> Result<(), String> {
    let quality = MusicQuality::parse(value).ok_or("Unsupported music quality")?;
    atomic_write_bytes(Path::new(QUALITY_FILE), quality.id().as_bytes(), 0o600, true)
        .map_err(|e| format!("Could not save music quality: {e}"))
}

const API_BASE: &str = "https://api.music.yandex.net";
const CLIENT_HEADER: (&str, &str) = ("X-Yandex-Music-Client", "YandexMusicAndroid/24023621");
const LANG_HEADER: (&str, &str) = ("Accept-Language", "ru");
const SIGN_SALT: &str = "XGRlBW9FXlekgbPrRHuSiA";

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_stop(_sig: std::os::raw::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

// --- Pure Rust RFC 1321 MD5 (zero external crates) ---
const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
    5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
    4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
    6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

const MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

pub(crate) fn md5_hex(input: &[u8]) -> String {
    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut msg = input.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, w) in m.iter_mut().enumerate() {
            *w = u32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a
                .wrapping_add(f)
                .wrapping_add(MD5_K[i])
                .wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(MD5_S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = String::with_capacity(32);
    for w in [a0, b0, c0, d0] {
        for byte in w.to_le_bytes() {
            use std::fmt::Write;
            let _ = write!(&mut out, "{byte:02x}");
        }
    }
    out
}

pub(crate) fn ymusic_stream_sign(path: &str, s: &str) -> String {
    let trimmed = path.strip_prefix('/').unwrap_or(path);
    md5_hex(format!("{SIGN_SALT}{trimmed}{s}").as_bytes())
}

pub(crate) fn build_stream_url(host: &str, codec: &str, path: &str, ts: &str, s: &str) -> String {
    let sign = ymusic_stream_sign(path, s);
    let trimmed = path.strip_prefix('/').unwrap_or(path);
    let c = if codec.is_empty() { "mp3" } else { codec };
    format!("https://{host}/get-{c}/{sign}/{ts}/{trimmed}")
}

pub(crate) fn format_cover_url(uri: Option<&str>) -> String {
    let Some(u) = uri else { return String::new(); };
    let u = u.trim();
    if u.is_empty() {
        return String::new();
    }
    let replaced = u.replace("%%", "200x200");
    if replaced.starts_with("http://") || replaced.starts_with("https://") {
        replaced
    } else {
        format!("https://{}", replaced.trim_start_matches('/'))
    }
}

fn format_avatar_url(avatar_id: Option<&str>) -> String {
    let Some(id) = avatar_id else { return String::new(); };
    let id = id.trim();
    if id.is_empty() {
        return String::new();
    }
    format!("https://avatars.yandex.net/get-yapic/{id}/islands-200")
}

pub(crate) fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push_str("%20");
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].trim().to_string())
}

pub(crate) 
fn parse_radio_browser_json(body: &[u8]) -> Option<(String, String)> {
    let text = std::str::from_utf8(body).ok()?;
    let json = Json::parse(text).ok()?;
    let arr = json.as_arr()?;
    let mut fallback: Option<(String, String)> = None;
    for item in arr {
        let name = item.get_str("name").unwrap_or("").trim();
        let url = item
            .get_str("url_resolved")
            .filter(|s| !s.trim().is_empty())
            .or_else(|| item.get_str("url"))
            .unwrap_or("")
            .trim();
        if name.is_empty() || !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        let codec = item.get_str("codec").unwrap_or("").to_ascii_lowercase();
        let url_low = url.to_ascii_lowercase();
        let is_ogg = codec.contains("ogg") || codec.contains("opus") || url_low.contains(".ogg") || url_low.contains(".opus");
        if !is_ogg {
            return Some((name.to_string(), url.to_string()));
        }
        if fallback.is_none() {
            fallback = Some((name.to_string(), url.to_string()));
        }
    }
    fallback
}

pub fn search_radio_browser(query: &str) -> Result<(String, String), String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("empty query".into());
    }
    let url = format!(
        "https://de1.api.radio-browser.info/json/stations/search?countrycode=RU&hidebroken=true&order=clickcount&reverse=true&limit=5&name={}",
        url_encode(q)
    );
    let body = crate::https::request_bytes(
        &url,
        None,
        &[("User-Agent", "AtriOS-Radio/1.0")],
        None,
        262_144,
        5,
        None,
    )?;
    parse_radio_browser_json(&body).ok_or_else(|| format!("station not found: {q}"))
}

fn parse_download_info_payload(raw: &[u8]) -> Result<(String, String, String, String), String> {
    let txt = String::from_utf8_lossy(raw);
    let trimmed = txt.trim();
    if trimmed.starts_with('{') {
        let j = Json::parse(trimmed)?;
        let host = j.get_str("host").ok_or("Missing host in download info")?.to_string();
        let path = j.get_str("path").ok_or("Missing path in download info")?.to_string();
        let ts = j.get_str("ts").ok_or("Missing ts in download info")?.to_string();
        let s = j.get_str("s").ok_or("Missing s in download info")?.to_string();
        return Ok((host, path, ts, s));
    }
    let host = xml_tag(trimmed, "host").ok_or("Missing <host> in download info XML")?;
    let path = xml_tag(trimmed, "path").ok_or("Missing <path> in download info XML")?;
    let ts = xml_tag(trimmed, "ts").ok_or("Missing <ts> in download info XML")?;
    let s = xml_tag(trimmed, "s").ok_or("Missing <s> in download info XML")?;
    Ok((host, path, ts, s))
}

// --- Auth & Status Structures ---
#[derive(Clone, Debug, Default)]
pub struct YMusicAuth {
    pub token: String,
    pub uid: i64,
    pub login: String,
    pub display_name: String,
    pub avatar_url: String,
}

#[derive(Clone, Debug)]
pub struct TrackInfo {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_id: String,
    pub cover_url: String,
    pub duration_ms: i64,
    pub liked: bool,
}

#[derive(Clone, Debug)]
pub struct AlbumInfo {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub year: i64,
    pub track_count: i64,
    pub cover_url: String,
}

#[derive(Clone, Debug)]
pub struct YMusicStatus {
    pub logged_in: bool,
    pub login: String,
    pub display_name: String,
    pub avatar_url: String,
    pub uid: i64,
    pub state: String,
    pub mode: String,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: String,
    pub next_title: String,
    pub next_artist: String,
    pub next_cover_url: String,
    pub prev_title: String,
    pub prev_artist: String,
    pub prev_cover_url: String,
    pub duration_ms: i64,
    pub position_ms: i64,
    pub started_ts: i64,
    pub seek_id: String,
    pub seek_state: String,
    pub liked: bool,
    pub repeat: bool,
    pub can_prev: bool,
    pub can_next: bool,
    pub station: String,
    pub wave_label: String,
    pub wave_seed_title: String,
    pub queue_ids: Vec<String>,
    pub queue_album_ids: Vec<String>,
    pub queue_index: usize,
    pub error: Option<String>,
    pub seq: u64,
    pub updated_ms: i64,
    pub updated_ts: i64,
}

impl YMusicStatus {
    pub fn default_idle() -> Self {
        let auth = load_auth();
        let now_ms = now_unix_ms();
        Self {
            logged_in: auth.is_some(),
            login: auth.as_ref().map(|a| a.login.clone()).unwrap_or_default(),
            display_name: auth.as_ref().map(|a| a.display_name.clone()).unwrap_or_default(),
            avatar_url: auth.as_ref().map(|a| a.avatar_url.clone()).unwrap_or_default(),
            uid: auth.as_ref().map(|a| a.uid).unwrap_or(0),
            state: "idle".into(),
            mode: "none".into(),
            track_id: String::new(),
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            cover_url: String::new(),
            next_title: String::new(),
            next_artist: String::new(),
            next_cover_url: String::new(),
            prev_title: String::new(),
            prev_artist: String::new(),
            prev_cover_url: String::new(),
            duration_ms: 0,
            position_ms: 0,
            started_ts: 0,
            seek_id: String::new(),
            seek_state: String::new(),
            liked: false,
            repeat: false,
            can_prev: false,
            can_next: true,
            station: String::new(),
            wave_label: String::new(),
            wave_seed_title: String::new(),
            queue_ids: Vec::new(),
            queue_album_ids: Vec::new(),
            queue_index: 0,
            error: None,
            seq: 0,
            updated_ms: now_ms,
            updated_ts: now_ms / 1000,
        }
    }

    pub fn from_json(j: &Json) -> Self {
        let mut st = Self::default_idle();
        if let Some(s) = j.get_str("state") {
            if !s.is_empty() {
                st.state = s.into();
            }
        }
        if let Some(s) = j.get_str("mode") {
            if !s.is_empty() {
                st.mode = s.into();
            }
        }
        if let Some(s) = j.get_str("track_id") {
            st.track_id = s.into();
        }
        if let Some(s) = j.get_str("title") {
            st.title = s.into();
        }
        if let Some(s) = j.get_str("artist") {
            st.artist = s.into();
        }
        if let Some(s) = j.get_str("album") {
            st.album = s.into();
        }
        if let Some(s) = j.get_str("cover_url") {
            st.cover_url = s.into();
        }
        if let Some(s) = j.get_str("next_title") { st.next_title = s.into(); }
        if let Some(s) = j.get_str("next_artist") { st.next_artist = s.into(); }
        if let Some(s) = j.get_str("next_cover_url") { st.next_cover_url = s.into(); }
        if let Some(s) = j.get_str("prev_title") { st.prev_title = s.into(); }
        if let Some(s) = j.get_str("prev_artist") { st.prev_artist = s.into(); }
        if let Some(s) = j.get_str("prev_cover_url") { st.prev_cover_url = s.into(); }
        if let Some(n) = j.get("duration_ms").and_then(|v| v.as_i64()) {
            st.duration_ms = n.max(0);
        }
        if let Some(n) = j.get("position_ms").and_then(|v| v.as_i64()) {
            st.position_ms = n.max(0);
        }
        if let Some(n) = j.get("started_ts").and_then(|v| v.as_i64()) {
            st.started_ts = n.max(0);
        }
        st.seek_id = j.get_str("seek_id").unwrap_or("").into();
        st.seek_state = j.get_str("seek_state").unwrap_or("").into();
        if let Some(b) = j.get("liked").and_then(|v| v.as_bool()) {
            st.liked = b;
        }
        if let Some(b) = j.get("repeat").and_then(|v| v.as_bool()) {
            st.repeat = b;
        }
        if let Some(b) = j.get("can_prev").and_then(|v| v.as_bool()) {
            st.can_prev = b;
        }
        if let Some(b) = j.get("can_next").and_then(|v| v.as_bool()) {
            st.can_next = b;
        }
        if let Some(arr) = j.get("queue_ids").and_then(|v| v.as_arr()) {
            st.queue_ids = arr
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect::<Vec<String>>();
        }
        if let Some(arr) = j.get("queue_album_ids").and_then(|v| v.as_arr()) {
            st.queue_album_ids = arr
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect::<Vec<String>>();
        }
        if let Some(s) = j.get_str("station") {
            st.station = s.into();
        }
        if let Some(s) = j.get_str("wave_label") {
            st.wave_label = s.into();
        }
        if let Some(s) = j.get_str("wave_seed_title") {
            st.wave_seed_title = s.into();
        }
        if let Some(n) = j.get("queue_index").and_then(|v| v.as_i64()) {
            st.queue_index = n.max(0) as usize;
        }
        if let Some(s) = j.get_str("error") {
            if !s.is_empty() {
                st.error = Some(s.into());
            }
        }
        if let Some(n) = j.get("seq").and_then(|v| v.as_i64()) {
            st.seq = n.max(0) as u64;
        }
        if let Some(n) = j.get("updated_ms").and_then(|v| v.as_i64()) {
            st.updated_ms = n;
        }
        if let Some(n) = j.get("updated_ts").and_then(|v| v.as_i64()) {
            st.updated_ts = n;
            if st.updated_ms == 0 {
                st.updated_ms = n * 1000;
            }
        }
        // Always refresh auth fields from disk so login/logout is authoritative
        if let Some(auth) = load_auth() {
            st.logged_in = true;
            st.login = auth.login;
            st.display_name = auth.display_name;
            st.avatar_url = auth.avatar_url;
            st.uid = auth.uid;
        } else {
            st.logged_in = false;
            st.login.clear();
            st.display_name.clear();
            st.avatar_url.clear();
            st.uid = 0;
        }
        st
    }

    pub fn to_live_json(&self) -> Json {
        let mut snapshot = self.clone();
        snapshot.position_ms = position_at(self, now_unix_ms());
        snapshot.to_json()
    }

    pub fn to_json(&self) -> Json {
        obj(vec![
            ("logged_in", Json::Bool(self.logged_in)),
            ("login", Json::Str(self.login.clone())),
            ("display_name", Json::Str(self.display_name.clone())),
            ("avatar_url", Json::Str(self.avatar_url.clone())),
            ("uid", Json::Num(self.uid as f64)),
            ("state", Json::Str(self.state.clone())),
            ("mode", Json::Str(self.mode.clone())),
            ("track_id", Json::Str(self.track_id.clone())),
            ("title", Json::Str(self.title.clone())),
            ("artist", Json::Str(self.artist.clone())),
            ("album", Json::Str(self.album.clone())),
            ("cover_url", Json::Str(self.cover_url.clone())),
            ("next_title", Json::Str(self.next_title.clone())),
            ("next_artist", Json::Str(self.next_artist.clone())),
            ("next_cover_url", Json::Str(self.next_cover_url.clone())),
            ("prev_title", Json::Str(self.prev_title.clone())),
            ("prev_artist", Json::Str(self.prev_artist.clone())),
            ("prev_cover_url", Json::Str(self.prev_cover_url.clone())),
            ("duration_ms", Json::Num(self.duration_ms as f64)),
            ("position_ms", Json::Num(self.position_ms as f64)),
            ("started_ts", Json::Num(self.started_ts as f64)),
            ("seek_id", Json::Str(self.seek_id.clone())),
            ("seek_state", Json::Str(self.seek_state.clone())),
            ("liked", Json::Bool(self.liked)),
            ("repeat", Json::Bool(self.repeat)),
            ("can_prev", Json::Bool(self.can_prev)),
            ("can_next", Json::Bool(self.can_next)),
            ("ynison_enabled", Json::Bool(crate::ynison::is_ynison_enabled())),
            ("provider", Json::Str(if self.mode == "radio" { "radio".into() } else { "yandex".into() })),
            ("station", Json::Str(self.station.clone())),
            ("wave_label", Json::Str(self.wave_label.clone())),
            ("wave_seed_title", Json::Str(self.wave_seed_title.clone())),
            (
                "queue_ids",
                Json::Arr(
                    self.queue_ids
                        .iter()
                        .map(|s| Json::Str(s.clone()))
                        .collect::<Vec<Json>>(),
                ),
            ),
            (
                "queue_album_ids",
                Json::Arr(
                    self.queue_album_ids
                        .iter()
                        .map(|s| Json::Str(s.clone()))
                        .collect::<Vec<Json>>(),
                ),
            ),
            ("queue_index", Json::Num(self.queue_index as f64)),
            (
                "error",
                self.error.as_ref().map(|s| Json::Str(s.clone())).unwrap_or(Json::Null),
            ),
            ("audio_bass", Json::Num(if self.state == "playing" { read_audio_envelope().0 } else { 0.0 })),
            ("audio_mid", Json::Num(if self.state == "playing" { read_audio_envelope().1 } else { 0.0 })),
            ("audio_high", Json::Num(if self.state == "playing" { read_audio_envelope().2 } else { 0.0 })),
            ("audio_energy", Json::Num(if self.state == "playing" { read_audio_envelope().3 } else { 0.0 })),
            ("audio_beat", Json::Num(if self.state == "playing" { read_audio_envelope().4 } else { 0.0 })),
            ("seq", Json::Num(self.seq as f64)),
            ("updated_ms", Json::Num(self.updated_ms as f64)),
            ("updated_ts", Json::Num(self.updated_ts as f64)),
        ])
    }
}

pub fn load_auth_at(path: &Path) -> Option<YMusicAuth> {
    let txt = fs::read_to_string(path).ok()?;
    let j = Json::parse(&txt).ok()?;
    let token = j.get_str("token")?.trim().to_string();
    if token.is_empty() {
        return None;
    }
    Some(YMusicAuth {
        token,
        uid: j.get("uid").and_then(|v| v.as_i64()).unwrap_or(0),
        login: j.get_str("login").unwrap_or("").to_string(),
        display_name: j.get_str("display_name").unwrap_or("").to_string(),
        avatar_url: j.get_str("avatar_url").unwrap_or("").to_string(),
    })
}

pub fn load_auth() -> Option<YMusicAuth> {
    load_auth_at(Path::new(YMUSIC_CONFIG_FILE))
}

pub fn save_auth_at(path: &Path, auth: &YMusicAuth) -> Result<(), String> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let j = obj(vec![
        ("token", Json::Str(auth.token.clone())),
        ("uid", Json::Num(auth.uid as f64)),
        ("login", Json::Str(auth.login.clone())),
        ("display_name", Json::Str(auth.display_name.clone())),
        ("avatar_url", Json::Str(auth.avatar_url.clone())),
    ]);
    let body = format!("{}\n", j.to_string_pretty());
    atomic_write_bytes(path, body.as_bytes(), 0o600, true).map_err(|e| e.to_string())
}

pub fn read_status() -> YMusicStatus {
    if let Ok(txt) = fs::read_to_string(YMUSIC_STATUS_FILE) {
        if let Ok(j) = Json::parse(&txt) {
            return YMusicStatus::from_json(&j);
        }
    }
    YMusicStatus::default_idle()
}

pub fn read_status_json() -> Json {
    read_status().to_live_json()
}

pub(crate) fn position_at(st: &YMusicStatus, now_ms: i64) -> i64 {
    let elapsed = if st.state == "playing" && st.started_ts > 0 {
        let start_ms = if st.started_ts > 10_000_000_000 { st.started_ts } else { st.started_ts * 1000 };
        now_ms.saturating_sub(start_ms).max(0)
    } else {
        0
    };
    let pos = st.position_ms.saturating_add(elapsed).max(0);
    if st.duration_ms > 0 { pos.min(st.duration_ms) } else { pos }
}

pub(crate) fn write_status(st: &mut YMusicStatus) {
    let now_ms = now_unix_ms();
    let prev = STATUS_SEQ.load(Ordering::SeqCst).max(st.seq);
    let next_seq = prev.saturating_add(1).max(now_ms.max(0) as u64);
    STATUS_SEQ.store(next_seq, Ordering::SeqCst);
    st.seq = next_seq;
    st.updated_ms = now_ms;
    st.updated_ts = now_ms / 1000;
    if let Some(p) = Path::new(YMUSIC_STATUS_FILE).parent() {
        let _ = fs::create_dir_all(p);
    }
    let body = format!("{}\n", st.to_json().to_string_pretty());
    let _ = atomic_write_bytes(Path::new(YMUSIC_STATUS_FILE), body.as_bytes(), 0o644, false);
    let playing_flag = if matches!(st.state.as_str(), "playing" | "loading") { b"1\n" } else { b"0\n" };
    let _ = atomic_write_bytes(Path::new("/var/run/atrios/ymusic-playing"), playing_flag, 0o644, false);
}

#[allow(dead_code)]
pub fn is_active() -> bool {
    if !Path::new(YMUSIC_CMD_SOCK).exists() {
        return false;
    }
    let st = read_status();
    matches!(st.state.as_str(), "playing" | "paused" | "loading")
}

pub fn now_playing() -> Option<(String, String)> {
    let st = read_status();
    if matches!(st.state.as_str(), "playing" | "paused") && !st.title.is_empty() {
        Some((st.title, st.artist))
    } else {
        None
    }
}

pub fn announce_now_playing() {
    let msg = match now_playing() {
        Some((title, artist)) if !artist.is_empty() => format!("Сейчас играет {artist} — {title}"),
        Some((title, _)) => format!("Сейчас играет {title}"),
        None => "Сейчас музыка не играет".to_string(),
    };
    println!("[ymusic] {msg}");
    let _ = Command::new("/usr/bin/atrios")
        .args(["screen", "ticker", &msg])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

// --- Yandex Music REST API ---
fn api_get_json(token: &str, endpoint: &str) -> Result<Json, String> {
    let url = format!("{API_BASE}{endpoint}");
    let auth_hdr = format!("OAuth {token}");
    let hdrs = [("Authorization", auth_hdr.as_str()), CLIENT_HEADER, LANG_HEADER];
    request_json(&url, None, &hdrs, None, 15, 2 * 1024 * 1024, None)
}

fn api_post_form_json(token: &str, endpoint: &str, form_body: &str) -> Result<Json, String> {
    let url = format!("{API_BASE}{endpoint}");
    let auth_hdr = format!("OAuth {token}");
    let hdrs = [
        ("Authorization", auth_hdr.as_str()),
        CLIENT_HEADER,
        ("Content-Type", "application/x-www-form-urlencoded"),
        ("Accept", "application/json"),
    ];
    let bytes = request_bytes(&url, Some(form_body.as_bytes()), &hdrs, None, 15, 2 * 1024 * 1024, None)?;
    Json::parse(&String::from_utf8_lossy(&bytes))
}

fn api_post_json(token: &str, endpoint: &str, payload: &Json) -> Result<Json, String> {
    let url = format!("{API_BASE}{endpoint}");
    let auth_hdr = format!("OAuth {token}");
    let hdrs = [("Authorization", auth_hdr.as_str()), CLIENT_HEADER, LANG_HEADER];
    request_json(&url, Some(payload), &hdrs, None, 15, 512 * 1024, None)
}

pub fn login_with_token(raw_token: &str) -> Result<YMusicStatus, String> {
    let token = raw_token.trim().strip_prefix("OAuth ").unwrap_or(raw_token.trim()).trim();
    if token.len() < 10 {
        return Err("Invalid OAuth token".into());
    }
    let resp = api_get_json(token, "/account/status")?;
    let acc = resp
        .get("result")
        .and_then(|r| r.get("account"))
        .ok_or("Invalid Yandex Music token or account response")?;
    let uid = acc.get("uid").and_then(|v| v.as_i64()).unwrap_or(0);
    if uid <= 0 {
        return Err("Yandex Music token is not authorized".into());
    }
    let login = acc.get_str("login").unwrap_or("").to_string();
    let display_name = acc
        .get_str("displayName")
        .or_else(|| acc.get_str("fullName"))
        .unwrap_or(&login)
        .to_string();
    let avatar_url = format_avatar_url(
        resp.get("result")
            .and_then(|r| r.get("defaultAvatarId").or_else(|| acc.get("defaultAvatarId")))
            .and_then(|v| v.as_str())
    );
    let auth = YMusicAuth {
        token: token.to_string(),
        uid,
        login: login.clone(),
        display_name: display_name.clone(),
        avatar_url: avatar_url.clone(),
    };
    save_auth_at(Path::new(YMUSIC_CONFIG_FILE), &auth)?;
    let mut st = read_status();
    st.logged_in = true;
    st.uid = uid;
    st.login = login;
    st.display_name = display_name;
    st.avatar_url = avatar_url;
    st.error = None;
    write_status(&mut st);
    Ok(st)
}

pub fn logout() -> YMusicStatus {
    let _ = send_cmd_only("stop");
    let _ = fs::remove_file(YMUSIC_CONFIG_FILE);
    let mut st = YMusicStatus::default_idle();
    st.logged_in = false;
    st.state = "idle".into();
    st.mode = "none".into();
    write_status(&mut st);
    st
}

fn parse_track_json(t: &Json, liked_default: bool) -> Option<TrackInfo> {
    let id = match t.get("id") {
        Some(Json::Str(s)) if !s.is_empty() => s.clone(),
        Some(Json::Num(n)) => format!("{}", *n as i64),
        _ => return None,
    };
    let title = t.get_str("title").unwrap_or("Unknown Track").to_string();
    let artist = t
        .get("artists")
        .and_then(|a| a.as_arr())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.get_str("name"))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    let first_album = t.get("albums").and_then(|a| a.as_arr()).and_then(|arr| arr.first());
    let album = first_album.and_then(|al| al.get_str("title")).unwrap_or("").to_string();
    let album_id = first_album
        .and_then(|al| al.get("id"))
        .map(|v| match v {
            Json::Str(s) => s.clone(),
            Json::Num(n) => format!("{}", *n as i64),
            _ => String::new(),
        })
        .unwrap_or_default();
    let cover_url = format_cover_url(
        t.get_str("coverUri").or_else(|| first_album.and_then(|al| al.get_str("coverUri")))
    );
    let duration_ms = t.get("durationMs").and_then(|v| v.as_i64()).unwrap_or(0);
    Some(TrackInfo { id, title, artist, album, album_id, cover_url, duration_ms, liked: liked_default })
}

/// MarshalX rotor_station_tracks: works for user:onyourwave, genre:*, mood:*, activity:*
fn station_search_fallback_query(st: &str) -> &'static str {
    let s = st.to_lowercase();
    if s.contains("party") || s.contains("вечерин") {
        "танцевальная вечеринка хиты"
    } else if s.contains("workout") || s.contains("run") {
        "музыка для бега и тренировок"
    } else if s.contains("calm") || s.contains("chill") {
        "спокойная музыка чиллаут"
    } else if s.contains("happy") || s.contains("радост") {
        "весёлая радостная музыка"
    } else if s.contains("love") || s.contains("романт") {
        "романтическая музыка для влюбленных"
    } else if s.contains("energetic") || s.contains("бодр") {
        "бодрая энергичная музыка"
    } else if s.contains("sad") {
        "грустная лирическая музыка"
    } else if s.contains("electronic") {
        "электронная музыка"
    } else {
        "популярные хиты"
    }
}

/// MarshalX RotorSessionsMixin: POST /rotor/session/new (modern radio session API with queue dedup)
fn fetch_rotor_session_new(
    auth: &YMusicAuth,
    seed: &str,
    queue_ids: &[String],
) -> Result<(String, String, Vec<TrackInfo>), String> {
    let mut fields = vec![
        ("seeds", Json::Arr(vec![Json::Str(seed.into())])),
        ("includeTracksInResponse", Json::Bool(true)),
    ];
    if !queue_ids.is_empty() {
        fields.push((
            "queue",
            Json::Arr(
                queue_ids
                    .iter()
                    .take(25)
                    .map(|s| Json::Str(s.clone()))
                    .collect::<Vec<Json>>(),
            ),
        ));
    }
    let resp = api_post_json(&auth.token, "/rotor/session/new", &obj(fields))?;
    let res = resp.get("result").ok_or("Empty rotor session response")?;
    let sid = res.get_str("radioSessionId").unwrap_or("").to_string();
    let batch_id = res.get_str("batchId").unwrap_or("").to_string();
    let seq = res
        .get("sequence")
        .and_then(|v| v.as_arr())
        .ok_or("Missing sequence in rotor session")?;
    let tracks: Vec<TrackInfo> = seq
        .iter()
        .filter_map(|item| {
            let liked = item.get("liked").and_then(|v| v.as_bool()).unwrap_or(false);
            item.get("track").and_then(|t| parse_track_json(t, liked))
        })
        .collect::<Vec<TrackInfo>>();
    if tracks.is_empty() {
        return Err("Empty rotor session tracks".into());
    }
    Ok((sid, batch_id, tracks))
}

fn fetch_rotor_station_with_queue(
    auth: &YMusicAuth,
    station: &str,
    queue_ids: &[String],
) -> Result<(String, Vec<TrackInfo>), String> {
    let raw_st = station.trim();
    let st = match raw_st {
        "" => "user:onyourwave",
        "mood:party" => "activity:party",
        "activity:workout" => "activity:run",
        other => other,
    };
    // Prefer modern MarshalX RotorSessions API (/rotor/session/new) with up to 25 recent IDs for dedup
    let recent_q: Vec<String> = if queue_ids.len() > 25 {
        queue_ids[queue_ids.len() - 25..].to_vec()
    } else {
        queue_ids.to_vec()
    };
    if let Ok((_sid, bid, tracks)) = fetch_rotor_session_new(auth, st, &recent_q) {
        return Ok((bid, tracks));
    }
    let last_tid = recent_q.last().map(|s| s.as_str()).filter(|s| !s.is_empty());
    let ep = match last_tid {
        Some(tid) => {
            format!("/rotor/station/{st}/tracks?settings2=true&queue={}", url_encode(tid))
        }
        None => format!("/rotor/station/{st}/tracks?settings2=true"),
    };
    if let Ok(resp) = api_get_json(&auth.token, &ep) {
        if let Some(res) = resp.get("result") {
            let batch_id = res.get_str("batchId").unwrap_or("").to_string();
            if let Some(seq) = res.get("sequence").and_then(|v| v.as_arr()) {
                let mut tracks = Vec::new();
                for item in seq {
                    let liked = item.get("liked").and_then(|v| v.as_bool()).unwrap_or(false);
                    if let Some(tr) = item.get("track").and_then(|t| parse_track_json(t, liked)) {
                        tracks.push(tr);
                    }
                }
                if !tracks.is_empty() {
                    return Ok((batch_id, tracks));
                }
            }
        }
    }
    // Seamless fallback to catalog search if rotor station tag is unavailable on Yandex
    let fb_q = station_search_fallback_query(st);
    let tracks = fetch_search(auth, fb_q)?;
    Ok((String::new(), tracks))
}

fn fetch_rotor_station(
    auth: &YMusicAuth,
    station: &str,
    queue_track_id: Option<&str>,
) -> Result<(String, Vec<TrackInfo>), String> {
    let q_vec: Vec<String> = queue_track_id
        .filter(|s| !s.is_empty())
        .map(|s| vec![s.to_string()])
        .unwrap_or_default();
    fetch_rotor_station_with_queue(auth, station, &q_vec)
}

fn fetch_my_wave(auth: &YMusicAuth, queue_track_id: Option<&str>) -> Result<(String, Vec<TrackInfo>), String> {
    fetch_rotor_station(auth, "user:onyourwave", queue_track_id)
}

fn send_rotor_feedback_station(
    auth: &YMusicAuth,
    station: &str,
    batch_id: &str,
    kind: &str,
    track_id: Option<&str>,
    total_played_sec: Option<f64>,
) {
    let st = if station.trim().is_empty() { "user:onyourwave" } else { station.trim() };
    let mut fields = vec![
        ("type", Json::Str(kind.into())),
        ("timestamp", Json::Str(crate::sys::format_utc("%Y-%m-%dT%H:%M:%SZ", now_unix_i64()))),
    ];
    if let Some(tid) = track_id {
        fields.push(("trackId", Json::Str(tid.into())));
    }
    if let Some(secs) = total_played_sec {
        if secs.is_finite() && secs >= 0.0 {
            fields.push(("totalPlayedSeconds", Json::Num((secs * 10.0).round() / 10.0)));
        }
    }
    if kind == "radioStarted" {
        fields.push(("from", Json::Str("AtriOS-speaker".into())));
    }
    let ep = if batch_id.is_empty() {
        format!("/rotor/station/{st}/feedback")
    } else {
        format!("/rotor/station/{st}/feedback?batch-id={}", url_encode(batch_id))
    };
    let _ = api_post_json(&auth.token, &ep, &obj(fields));
}

fn send_rotor_feedback(
    auth: &YMusicAuth,
    batch_id: &str,
    kind: &str,
    track_id: Option<&str>,
    total_played_sec: Option<f64>,
) {
    send_rotor_feedback_station(auth, "user:onyourwave", batch_id, kind, track_id, total_played_sec);
}

/// MarshalX chart(): GET /landing3/chart
fn fetch_chart(auth: &YMusicAuth) -> Result<Vec<TrackInfo>, String> {
    let resp = api_get_json(&auth.token, "/landing3/chart")?;
    let arr = resp
        .get("result")
        .and_then(|r| r.get("chart"))
        .and_then(|c| c.get("tracks"))
        .and_then(|v| v.as_arr())
        .ok_or("Empty Yandex Music chart")?;
    let tracks: Vec<TrackInfo> = arr
        .iter()
        .take(30)
        .filter_map(|item| item.get("track").and_then(|t| parse_track_json(t, false)))
        .collect();
    if tracks.is_empty() {
        return Err("No playable tracks in chart".into());
    }
    Ok(tracks)
}

/// MarshalX users_playlists_list + users_playlists: supports direct "uid:kind" (including /feed generated playlists) or title search
fn fetch_user_playlist(auth: &YMusicAuth, query: &str) -> Result<Vec<TrackInfo>, String> {
    let raw = query.trim();
    let (owner_uid, kind) = if let Some((u_part, k_part)) = raw.split_once(':') {
        if let (Ok(u), Ok(k)) = (u_part.trim().parse::<i64>(), k_part.trim().parse::<i64>()) {
            (u, k)
        } else {
            return Err("Invalid playlist uid:kind".into());
        }
    } else {
        let q = raw.to_lowercase();
        let list_ep = format!("/users/{}/playlists/list", auth.uid);
        let resp = api_get_json(&auth.token, &list_ep)?;
        let arr = resp
            .get("result")
            .and_then(|v| v.as_arr())
            .ok_or("No playlists found")?;
        let chosen = arr
            .iter()
            .find(|pl| {
                let title = pl.get_str("title").unwrap_or("").to_lowercase();
                q.is_empty() || title.contains(&q)
            })
            .or_else(|| arr.first())
            .ok_or("User has no playlists")?;
        let k = chosen.get("kind").and_then(|v| v.as_i64()).ok_or("Playlist missing kind")?;
        (auth.uid, k)
    };
    let pl_ep = format!("/users/{owner_uid}/playlists/{kind}");
    let pl_resp = api_get_json(&auth.token, &pl_ep)?;
    let tr_arr = pl_resp
        .get("result")
        .and_then(|r| r.get("tracks"))
        .and_then(|v| v.as_arr())
        .ok_or("Playlist has no tracks")?;
    let tracks: Vec<TrackInfo> = tr_arr
        .iter()
        .take(100)
        .filter_map(|item| item.get("track").and_then(|t| parse_track_json(t, false)))
        .collect();
    if tracks.is_empty() {
        return Err("Playlist is empty".into());
    }
    Ok(tracks)
}

/// MarshalX queues_list + queue(id): continue playback from another Yandex Music device
fn fetch_remote_queue(auth: &YMusicAuth, queue_id: &str) -> Result<(Vec<TrackInfo>, usize), String> {
    let qid = if !queue_id.trim().is_empty() {
        queue_id.trim().to_string()
    } else {
        let list = api_get_json(&auth.token, "/queues")?;
        list.get("result")
            .and_then(|r| r.get("queues"))
            .and_then(|v| v.as_arr())
            .and_then(|arr| arr.first())
            .and_then(|q| q.get_str("id"))
            .map(|s| s.to_string())
            .ok_or("No active remote queues found")?
    };
    let q_resp = api_get_json(&auth.token, &format!("/queues/{}", url_encode(&qid)))?;
    let res = q_resp.get("result").ok_or("Empty queue response")?;
    let cur_idx = res.get("currentIndex").and_then(|v| v.as_i64()).unwrap_or(0).max(0) as usize;
    let raw_ids: Vec<String> = res
        .get("tracks")
        .and_then(|v| v.as_arr())
        .map(|arr| {
            arr.iter()
                .filter_map(|t| t.get_str("trackId").map(|s| s.to_string()))
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    if raw_ids.is_empty() {
        return Err("Remote queue is empty".into());
    }
    // Window around currentIndex so we stay fast & within 60 tracks
    let win_start = cur_idx.saturating_sub(5);
    let win_end = (win_start + 60).min(raw_ids.len());
    let slice = &raw_ids[win_start..win_end];
    let rel_idx = cur_idx.saturating_sub(win_start);
    let form = format!("track-ids={}", url_encode(&slice.join(",")));
    let det = api_post_form_json(&auth.token, "/tracks", &form)?;
    let tracks: Vec<TrackInfo> = det
        .get("result")
        .and_then(|v| v.as_arr())
        .map(|arr| {
            arr.iter()
                .filter_map(|t| parse_track_json(t, false))
                .collect::<Vec<TrackInfo>>()
        })
        .unwrap_or_default();
    if tracks.is_empty() {
        return Err("No playable tracks in remote queue".into());
    }
    let start_idx = rel_idx.min(tracks.len().saturating_sub(1));
    Ok((tracks, start_idx))
}

fn fetch_likes(auth: &YMusicAuth) -> Result<Vec<TrackInfo>, String> {
    use std::sync::{Mutex, OnceLock};
    static LIKES_LIST_CACHE: OnceLock<Mutex<(i64, i64, Vec<TrackInfo>)>> = OnceLock::new();
    let cache = LIKES_LIST_CACHE.get_or_init(|| Mutex::new((0, 0, Vec::new())));
    let now = now_unix_i64();
    if let Ok(g) = cache.lock() {
        if g.0 == auth.uid && now - g.1 < 60 && !g.2.is_empty() {
            return Ok(g.2.clone());
        }
    }
    let ep = format!("/users/{}/likes/tracks", auth.uid);
    let resp = api_get_json(&auth.token, &ep)?;
    let arr = resp
        .get("result")
        .and_then(|r| r.get("library"))
        .and_then(|l| l.get("tracks"))
        .and_then(|t| t.as_arr())
        .ok_or("No liked tracks found")?;
    let mut ids: Vec<String> = Vec::new();
    for item in arr.iter().take(500) {
        if let Some(id) = item.get_str("id") {
            ids.push(id.to_string());
        } else if let Some(n) = item.get("id").and_then(|v| v.as_i64()) {
            ids.push(n.to_string());
        }
    }
    if ids.is_empty() {
        return Err("Your Liked Tracks list is empty".into());
    }
    let mut tracks: Vec<TrackInfo> = Vec::with_capacity(ids.len());
    for chunk in ids.chunks(100) {
        let body = format!("track-ids={}", url_encode(&chunk.join(",")));
        if let Ok(detail) = api_post_form_json(&auth.token, "/tracks", &body) {
            if let Some(list) = detail.get("result").and_then(|r| r.as_arr()) {
                tracks.extend(list.iter().filter_map(|t| parse_track_json(t, true)));
            }
        }
    }
    if tracks.is_empty() {
        return Err("Could not parse liked tracks".into());
    }
    if let Ok(mut g) = cache.lock() {
        *g = (auth.uid, now, tracks.clone());
    }
    Ok(tracks)
}

fn normalize_search_text(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .chars()
        .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn clean_search_query(raw: &str) -> String {
    let mut s = raw
        .trim()
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '«' | '»' | '.' | ',' | '!' | '?'))
        .to_string();
    let lower_prefixes = [
        "атри, ", "атри ", "алиса, ", "алиса ", "пожалуйста ", "включи песню ", "поставь песню ", "включи трек ",
        "поставь трек ", "найди песню ", "найди трек ", "сыграй песню ", "песню ", "песня ",
        "трек ", "композицию ", "музыку ", "исполнителя ", "группу ", "группы ", "артиста ",
    ];
    loop {
        let low = s.to_lowercase().replace('ё', "е");
        let mut stripped = false;
        for pref in lower_prefixes {
            if low.starts_with(pref) {
                let char_cnt = pref.chars().count();
                s = s.chars().skip(char_cnt).collect::<String>().trim_start_matches(|c: char| matches!(c, ',' | ':' | '-' | ' ')).trim().to_string();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    for suf in [" пожалуйста", " в яндекс музыке", " на яндекс музыке"] {
        let low = s.to_lowercase().replace('ё', "е");
        if low.ends_with(suf) {
            let keep = s.chars().count().saturating_sub(suf.chars().count());
            s = s.chars().take(keep).collect::<String>().trim().to_string();
        }
    }
    s
}

fn strip_ru_case_endings(query: &str) -> String {
    query
        .split_whitespace()
        .map(|w| {
            let chars: Vec<char> = w.chars().collect();
            let n = chars.len();
            if n < 5 {
                return w.to_string();
            }
            let low: String = w.to_lowercase().replace('ё', "е");
            if let Some(stem) = low.strip_suffix("ова") {
                return format!("{stem}ов");
            }
            if let Some(stem) = low.strip_suffix("ева") {
                return format!("{stem}ев");
            }
            if let Some(stem) = low.strip_suffix("ина") {
                return format!("{stem}ин");
            }
            if let Some(stem) = low.strip_suffix("ия") {
                return format!("{stem}ий");
            }
            if let Some(stem) = low.strip_suffix("ого") {
                return format!("{stem}ый");
            }
            if let Some(stem) = low.strip_suffix("ую") {
                return format!("{stem}ая");
            }
            w.to_string()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_playable_track_json(t: &Json) -> Option<TrackInfo> {
    if t.get("available").and_then(|v| v.as_bool()) == Some(false) {
        return None;
    }
    parse_track_json(t, false)
}

fn rank_search_tracks(query: &str, tracks: Vec<TrackInfo>) -> Vec<TrackInfo> {
    let q_norm = normalize_search_text(query);
    let q_tokens: Vec<&str> = q_norm.split_whitespace().filter(|w| w.chars().count() >= 2).collect();
    const JUNK: &[&str] = &[
        "karaoke", "караоке", "minus", "минус", "cover", "кавер", "8-bit", "8 bit",
        "ringtone", "рингтон", "tribute", "трибьют", "sped up", "slowed", "nightcore",
        "instrumental", "инструментал", "remix", "ремикс",
    ];

    let mut scored: Vec<(i32, usize, TrackInfo)> = tracks
        .into_iter()
        .enumerate()
        .map(|(idx, tr)| {
            let title_n = normalize_search_text(&tr.title);
            let artist_n = normalize_search_text(&tr.artist);
            let combined = format!("{artist_n} {title_n}");
            let mut score: i32 = 20 - (idx as i32).min(20);
            if !q_norm.is_empty() {
                if title_n == q_norm {
                    score += 50;
                } else if artist_n == q_norm {
                    score += 40;
                } else if title_n.contains(&q_norm) || artist_n.contains(&q_norm) {
                    score += 25;
                }
            }
            let mut matched_tokens = 0i32;
            for tok in &q_tokens {
                if combined.contains(tok) {
                    matched_tokens += 1;
                    score += 10;
                }
            }
            if !q_tokens.is_empty() && matched_tokens as usize == q_tokens.len() {
                score += 25;
            }
            for &junk in JUNK {
                if combined.contains(junk) && !q_norm.contains(junk) {
                    score -= 45;
                }
            }
            if tr.duration_ms > 0 && tr.duration_ms < 45_000 {
                score -= 20;
            }
            (score, idx, tr)
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

    let mut seen_ids = std::collections::HashSet::new();
    let mut seen_keys = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (_, _, tr) in scored {
        if !seen_ids.insert(tr.id.clone()) {
            continue;
        }
        let dedup_key = format!(
            "{}|{}",
            normalize_search_text(&tr.artist),
            normalize_search_text(&tr.title)
        );
        if !seen_keys.insert(dedup_key) {
            continue;
        }
        out.push(tr);
        if out.len() >= 25 {
            break;
        }
    }
    out
}

fn fetch_artist_top_tracks(auth: &YMusicAuth, artist_id: &str) -> Result<Vec<TrackInfo>, String> {
    let ep = format!("/artists/{}/tracks?page=0&page-size=25", url_encode(artist_id));
    let resp = api_get_json(&auth.token, &ep)?;
    let arr = resp
        .get("result")
        .and_then(|r| r.get("tracks"))
        .and_then(|v| v.as_arr())
        .ok_or("Artist tracks missing")?;
    let tracks: Vec<TrackInfo> = arr.iter().filter_map(parse_playable_track_json).collect();
    if tracks.is_empty() {
        return Err("No playable artist tracks".into());
    }
    Ok(tracks)
}

fn fetch_search_once(auth: &YMusicAuth, q: &str) -> Result<Vec<TrackInfo>, String> {
    let ep = format!("/search?type=all&page=0&nocorrect=false&text={}", url_encode(q));
    let resp = api_get_json(&auth.token, &ep)?;
    let res = resp.get("result").ok_or_else(|| format!("Nothing found for \"{q}\""))?;

    let mut candidates: Vec<TrackInfo> = Vec::new();
    let q_norm = normalize_search_text(q);
    let q_words = q_norm.split_whitespace().count();

    if let Some(best) = res.get("best") {
        let btype = best.get_str("type").unwrap_or("");
        if let Some(bres) = best.get("result") {
            match btype {
                "artist" => {
                    let artist_name = normalize_search_text(bres.get_str("name").unwrap_or(""));
                    let looks_like_artist_only = q_words <= 3
                        || (!artist_name.is_empty() && (q_norm == artist_name || artist_name.contains(&q_norm)));
                    let aid = match bres.get("id") {
                        Some(Json::Str(s)) if !s.is_empty() => Some(s.clone()),
                        Some(Json::Num(n)) => Some(format!("{}", *n as i64)),
                        _ => None,
                    };
                    if looks_like_artist_only {
                        if let Some(id) = aid {
                            if let Ok(artist_tracks) = fetch_artist_top_tracks(auth, &id) {
                                return Ok(rank_search_tracks("", artist_tracks));
                            }
                        }
                    }
                }
                "album" if q_norm.contains("альбом") => {
                    let aid = match bres.get("id") {
                        Some(Json::Str(s)) if !s.is_empty() => Some(s.clone()),
                        Some(Json::Num(n)) => Some(format!("{}", *n as i64)),
                        _ => None,
                    };
                    if let Some(id) = aid {
                        if let Ok(alb_tracks) = fetch_album_tracks(auth, &id) {
                            return Ok(alb_tracks);
                        }
                    }
                }
                "track" => {
                    if let Some(tr) = parse_playable_track_json(bres) {
                        candidates.push(tr);
                    }
                }
                _ => {}
            }
        }
    }

    if let Some(arr) = res
        .get("tracks")
        .and_then(|t| t.get("results"))
        .and_then(|v| v.as_arr())
    {
        for t in arr.iter().take(25) {
            if let Some(tr) = parse_playable_track_json(t) {
                candidates.push(tr);
            }
        }
    }

    if candidates.is_empty() {
        if let Some(first_artist) = res
            .get("artists")
            .and_then(|a| a.get("results"))
            .and_then(|v| v.as_arr())
            .and_then(|arr| arr.first())
        {
            let aid = match first_artist.get("id") {
                Some(Json::Str(s)) if !s.is_empty() => Some(s.clone()),
                Some(Json::Num(n)) => Some(format!("{}", *n as i64)),
                _ => None,
            };
            if let Some(id) = aid {
                if let Ok(artist_tracks) = fetch_artist_top_tracks(auth, &id) {
                    return Ok(rank_search_tracks("", artist_tracks));
                }
            }
        }
        return Err(format!("No tracks found for \"{q}\""));
    }

    let ranked = rank_search_tracks(q, candidates);
    if ranked.is_empty() {
        return Err(format!("No tracks found for \"{q}\""));
    }
    Ok(ranked)
}

fn fetch_search(auth: &YMusicAuth, query: &str) -> Result<Vec<TrackInfo>, String> {
    let q = clean_search_query(query);
    if q.is_empty() {
        return Err("Search query is empty".into());
    }
    if let Ok(tracks) = fetch_search_once(auth, &q) {
        return Ok(tracks);
    }
    let alt = strip_ru_case_endings(&q);
    if !alt.is_empty() && alt != q {
        if let Ok(tracks) = fetch_search_once(auth, &alt) {
            return Ok(tracks);
        }
    }
    Err(format!("No tracks found for \"{q}\""))
}

fn fetch_single_track(auth: &YMusicAuth, track_id: &str) -> Result<Vec<TrackInfo>, String> {
    let tid = track_id.trim();
    if tid.is_empty() {
        return Err("Empty track_id".into());
    }
    let body = format!("track-ids={}", url_encode(tid));
    let detail = api_post_form_json(&auth.token, "/tracks", &body)?;
    let arr = detail
        .get("result")
        .and_then(|v| v.as_arr())
        .ok_or("Track not found")?;
    let tracks: Vec<TrackInfo> = arr
        .iter()
        .filter_map(|t| parse_track_json(t, false))
        .collect();
    if tracks.is_empty() {
        return Err("Track not playable".into());
    }
    Ok(tracks)
}

fn parse_album_json(al: &Json) -> Option<AlbumInfo> {
    let id = match al.get("id") {
        Some(Json::Str(s)) if !s.is_empty() => s.clone(),
        Some(Json::Num(n)) => format!("{}", *n as i64),
        _ => return None,
    };
    let title = al.get_str("title").unwrap_or("Unknown Album").to_string();
    let artist = al
        .get("artists")
        .and_then(|a| a.as_arr())
        .map(|arr| arr.iter().filter_map(|x| x.get_str("name")).collect::<Vec<_>>().join(", "))
        .unwrap_or_default();
    let year = al.get("year").and_then(|v| v.as_i64()).unwrap_or(0);
    let track_count = al.get("trackCount").and_then(|v| v.as_i64()).unwrap_or(0);
    let cover_url = format_cover_url(al.get_str("coverUri"));
    Some(AlbumInfo { id, title, artist, year, track_count, cover_url })
}

fn fetch_album_tracks(auth: &YMusicAuth, album_id: &str) -> Result<Vec<TrackInfo>, String> {
    let aid = album_id.trim();
    if aid.is_empty() {
        return Err("Empty album_id".into());
    }
    let ep = format!("/albums/{}/with-tracks", url_encode(aid));
    let resp = api_get_json(&auth.token, &ep)?;
    let res = resp.get("result").ok_or("Album not found")?;
    let album_cover = format_cover_url(res.get_str("coverUri"));
    let album_title = res.get_str("title").unwrap_or("").to_string();
    let mut tracks = Vec::new();
    if let Some(vols) = res.get("volumes").and_then(|v| v.as_arr()) {
        for vol in vols {
            if let Some(arr) = vol.as_arr() {
                for item in arr {
                    if let Some(mut tr) = parse_track_json(item, false) {
                        if tr.cover_url.is_empty() {
                            tr.cover_url = album_cover.clone();
                        }
                        if tr.album.is_empty() {
                            tr.album = album_title.clone();
                        }
                        tracks.push(tr);
                    }
                }
            }
        }
    }
    if tracks.is_empty() {
        return Err("Album has no playable tracks".into());
    }
    Ok(tracks)
}

pub fn search_catalog_json(query: &str) -> Result<(Vec<Json>, Vec<Json>), String> {
    let auth = load_auth().ok_or("Not logged in to Yandex Music")?;
    let q = query.trim();
    if q.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let ep = format!("/search?type=all&page=0&nocorrect=false&text={}", url_encode(q));
    let resp = api_get_json(&auth.token, &ep)?;
    let res = resp.get("result").ok_or("Empty search result")?;

    let tracks: Vec<Json> = res
        .get("tracks")
        .and_then(|t| t.get("results"))
        .and_then(|v| v.as_arr())
        .map(|arr| {
            arr.iter()
                .take(12)
                .filter_map(|t| parse_track_json(t, false))
                .map(|t| {
                    obj(vec![
                        ("id", Json::Str(t.id)),
                        ("title", Json::Str(t.title)),
                        ("artist", Json::Str(t.artist)),
                        ("album", Json::Str(t.album)),
                        ("cover_url", Json::Str(t.cover_url)),
                        ("duration_ms", Json::Num(t.duration_ms as f64)),
                    ])
                })
                .collect()
        })
        .unwrap_or_default();

    let albums: Vec<Json> = res
        .get("albums")
        .and_then(|a| a.get("results"))
        .and_then(|v| v.as_arr())
        .map(|arr| {
            arr.iter()
                .take(8)
                .filter_map(parse_album_json)
                .map(|a| {
                    obj(vec![
                        ("id", Json::Str(a.id)),
                        ("title", Json::Str(a.title)),
                        ("artist", Json::Str(a.artist)),
                        ("year", Json::Num(a.year as f64)),
                        ("track_count", Json::Num(a.track_count as f64)),
                        ("cover_url", Json::Str(a.cover_url)),
                    ])
                })
                .collect()
        })
        .unwrap_or_default();

    Ok((tracks, albums))
}

#[allow(dead_code)]
pub fn search_tracks_json(query: &str) -> Result<Vec<Json>, String> {
    Ok(search_catalog_json(query)?.0)
}

pub fn fetch_collection_json() -> Result<Json, String> {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Mutex, OnceLock};
    static COLLECTION_CACHE: OnceLock<Mutex<(i64, i64, Json)>> = OnceLock::new();
    let cache = COLLECTION_CACHE.get_or_init(|| Mutex::new((0, 0, Json::Null)));
    let auth = load_auth().ok_or("Not logged in to Yandex Music")?;
    let now = now_unix_i64();
    if let Ok(g) = cache.lock() {
        if g.0 == auth.uid && now - g.1 < 300 && !matches!(g.2, Json::Null) {
            return Ok(g.2.clone());
        }
    }

    // 1. Liked tracks (total count + top 30 metadata)
    let mut likes_count: i64 = 0;
    let mut liked_tracks_parsed: Vec<TrackInfo> = Vec::new();
    if let Ok(resp) = api_get_json(&auth.token, &format!("/users/{}/likes/tracks", auth.uid)) {
        if let Some(arr) = resp
            .get("result")
            .and_then(|r| r.get("library"))
            .and_then(|l| l.get("tracks"))
            .and_then(|v| v.as_arr())
        {
            likes_count = arr.len() as i64;
            let mut ids: Vec<String> = Vec::new();
            for item in arr.iter().take(300) {
                if let Some(id) = item.get_str("id") {
                    ids.push(id.to_string());
                } else if let Some(n) = item.get("id").and_then(|v| v.as_i64()) {
                    ids.push(n.to_string());
                }
            }
            for chunk in ids.chunks(100) {
                let body = format!("track-ids={}", url_encode(&chunk.join(",")));
                if let Ok(detail) = api_post_form_json(&auth.token, "/tracks", &body) {
                    if let Some(list) = detail.get("result").and_then(|r| r.as_arr()) {
                        liked_tracks_parsed.extend(list.iter().filter_map(|t| parse_track_json(t, true)));
                    }
                }
            }
        }
    }

    let liked_tracks_json: Vec<Json> = liked_tracks_parsed
        .iter()
        .map(|t| {
            obj(vec![
                ("id", Json::Str(t.id.clone())),
                ("title", Json::Str(t.title.clone())),
                ("artist", Json::Str(t.artist.clone())),
                ("album", Json::Str(t.album.clone())),
                ("cover_url", Json::Str(t.cover_url.clone())),
                ("duration_ms", Json::Num(t.duration_ms as f64)),
            ])
        })
        .collect();

    // 2. Favorite artists: combine /users/{uid}/likes/artists with top artists from liked tracks
    let mut favorite_artists: Vec<Json> = Vec::new();
    let mut seen_artists: HashSet<String> = HashSet::new();
    let mut liked_artist_counts: HashMap<String, (usize, String)> = HashMap::new();
    for tr in &liked_tracks_parsed {
        let main_a = tr.artist.split(',').next().unwrap_or("").trim();
        if !main_a.is_empty() {
            let e = liked_artist_counts
                .entry(main_a.to_string())
                .or_insert_with(|| (0, tr.cover_url.clone()));
            e.0 += 1;
            if e.1.is_empty() && !tr.cover_url.is_empty() {
                e.1 = tr.cover_url.clone();
            }
        }
    }
    if let Ok(resp) = api_get_json(&auth.token, &format!("/users/{}/likes/artists", auth.uid)) {
        if let Some(arr) = resp.get("result").and_then(|v| v.as_arr()) {
            for item in arr.iter().take(10) {
                let a = item.get("artist").unwrap_or(item);
                let name = a.get_str("name").unwrap_or("").trim().to_string();
                if name.is_empty() || !seen_artists.insert(name.to_lowercase()) {
                    continue;
                }
                let id = match a.get("id") {
                    Some(Json::Str(s)) => s.clone(),
                    Some(Json::Num(n)) => format!("{}", *n as i64),
                    _ => name.clone(),
                };
                let cov_uri = a
                    .get("cover")
                    .and_then(|c| c.get_str("uri"))
                    .or_else(|| a.get_str("ogImage"));
                let cov = format_cover_url(cov_uri);
                let cnt = liked_artist_counts.get(&name).map(|x| x.0).unwrap_or(0);
                favorite_artists.push(obj(vec![
                    ("id", Json::Str(id)),
                    ("name", Json::Str(name)),
                    ("cover_url", Json::Str(cov)),
                    ("track_count", Json::Num(cnt as f64)),
                ]));
            }
        }
    }
    if favorite_artists.len() < 8 {
        let mut ranked: Vec<(String, usize, String)> = liked_artist_counts
            .into_iter()
            .map(|(n, (c, cov))| (n, c, cov))
            .collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1));
        for (name, cnt, cov) in ranked {
            if favorite_artists.len() >= 10 {
                break;
            }
            if !seen_artists.insert(name.to_lowercase()) {
                continue;
            }
            favorite_artists.push(obj(vec![
                ("id", Json::Str(name.clone())),
                ("name", Json::Str(name)),
                ("cover_url", Json::Str(cov)),
                ("track_count", Json::Num(cnt as f64)),
            ]));
        }
    }

    // 3. User playlists (/users/{uid}/playlists/list)
    let mut playlists: Vec<Json> = Vec::new();
    if let Ok(resp) = api_get_json(&auth.token, &format!("/users/{}/playlists/list", auth.uid)) {
        if let Some(arr) = resp.get("result").and_then(|v| v.as_arr()) {
            for pl in arr.iter().take(12) {
                let title = pl.get_str("title").unwrap_or("").trim().to_string();
                if title.is_empty() {
                    continue;
                }
                let kind = pl.get("kind").and_then(|v| v.as_i64()).unwrap_or(0);
                let track_count = pl.get("trackCount").and_then(|v| v.as_i64()).unwrap_or(0);
                let cov_uri = pl
                    .get("cover")
                    .and_then(|c| {
                        c.get_str("uri").or_else(|| {
                            c.get("itemsUri")
                                .and_then(|u| u.as_arr())
                                .and_then(|a| a.first())
                                .and_then(|v| v.as_str())
                        })
                    })
                    .or_else(|| pl.get_str("ogImage"));
                playlists.push(obj(vec![
                    ("kind", Json::Num(kind as f64)),
                    ("title", Json::Str(title)),
                    ("track_count", Json::Num(track_count as f64)),
                    ("cover_url", Json::Str(format_cover_url(cov_uri))),
                ]));
            }
        }
    }

    // 4. Liked albums (/users/{uid}/likes/albums -> POST /albums)
    let mut liked_albums: Vec<Json> = Vec::new();
    if let Ok(resp) = api_get_json(&auth.token, &format!("/users/{}/likes/albums", auth.uid)) {
        if let Some(arr) = resp.get("result").and_then(|v| v.as_arr()) {
            let mut album_ids: Vec<String> = Vec::new();
            for item in arr.iter().take(12) {
                let id_v = item.get("id").or_else(|| item.get("album").and_then(|a| a.get("id")));
                match id_v {
                    Some(Json::Str(s)) if !s.is_empty() => album_ids.push(s.clone()),
                    Some(Json::Num(n)) => album_ids.push(format!("{}", *n as i64)),
                    _ => {}
                }
            }
            if !album_ids.is_empty() {
                let body = format!("album-ids={}", url_encode(&album_ids.join(",")));
                if let Ok(detail) = api_post_form_json(&auth.token, "/albums", &body) {
                    if let Some(list) = detail.get("result").and_then(|v| v.as_arr()) {
                        for al in list.iter().filter_map(parse_album_json) {
                            liked_albums.push(obj(vec![
                                ("id", Json::Str(al.id)),
                                ("title", Json::Str(al.title)),
                                ("artist", Json::Str(al.artist)),
                                ("year", Json::Num(al.year as f64)),
                                ("track_count", Json::Num(al.track_count as f64)),
                                ("cover_url", Json::Str(al.cover_url)),
                            ]));
                        }
                    }
                }
            }
        }
    }

    // 5. Dislikes count
    let mut dislikes_count: i64 = 0;
    if let Ok(resp) = api_get_json(&auth.token, &format!("/users/{}/dislikes/tracks", auth.uid)) {
        if let Some(arr) = resp
            .get("result")
            .and_then(|r| r.get("library"))
            .and_then(|l| l.get("tracks"))
            .and_then(|v| v.as_arr())
        {
            dislikes_count = arr.len() as i64;
        }
    }

    let result = obj(vec![
        ("likes_count", Json::Num(likes_count as f64)),
        ("dislikes_count", Json::Num(dislikes_count as f64)),
        ("liked_tracks", Json::Arr(liked_tracks_json)),
        ("favorite_artists", Json::Arr(favorite_artists)),
        ("playlists", Json::Arr(playlists)),
        ("liked_albums", Json::Arr(liked_albums)),
    ]);
    if let Ok(mut g) = cache.lock() {
        *g = (auth.uid, now, result.clone());
    }
    Ok(result)
}

pub fn fetch_orbs_json() -> Result<Vec<Json>, String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static ORB_CACHE: OnceLock<Mutex<(i64, Vec<Json>)>> = OnceLock::new();
    let cache = ORB_CACHE.get_or_init(|| Mutex::new((0, Vec::new())));
    let now = now_unix_i64();
    if let Ok(g) = cache.lock() {
        if !g.1.is_empty() && now - g.0 < 600 {
            return Ok(g.1.clone());
        }
    }

    let auth = load_auth().ok_or("Not logged in to Yandex Music")?;
    let mut orbs: Vec<Json> = Vec::new();
    let palette = [
        "#6D4AFF", "#E65C00", "#FF1F8E", "#00C896", "#3D7EFF", "#FF6D00", "#B24BF3"
    ];
    let mut color_idx = 0usize;

    // 1. Extract top favorite artists from user's Liked tracks (with real cover art!)
    if let Ok(liked) = fetch_likes(&auth) {
        let mut counts: HashMap<String, (usize, String)> = HashMap::new();
        for tr in liked.iter().take(60) {
            let main_artist = tr.artist.split(',').next().unwrap_or("").trim();
            if main_artist.is_empty() {
                continue;
            }
            let entry = counts
                .entry(main_artist.to_string())
                .or_insert_with(|| (0, tr.cover_url.clone()));
            entry.0 += 1;
            if entry.1.is_empty() && !tr.cover_url.is_empty() {
                entry.1 = tr.cover_url.clone();
            }
        }
        let mut ranked: Vec<(String, usize, String)> = counts
            .into_iter()
            .map(|(name, (cnt, cov))| (name, cnt, cov))
            .collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1));
        for (artist, _cnt, cov) in ranked.into_iter().take(4) {
            let col = palette[color_idx % palette.len()];
            color_idx += 1;
            orbs.push(obj(vec![
                ("id", Json::Str(format!("artist:{artist}"))),
                ("title", Json::Str(artist.clone())),
                ("subtitle", Json::Str("Артист".into())),
                ("mode", Json::Str("search".into())),
                ("query", Json::Str(artist)),
                ("cover_url", Json::Str(cov)),
                ("color", Json::Str(col.into())),
            ]));
        }
    }

    // 2. Add personalized Yandex Music dashboard stations (/rotor/stations/dashboard)
    if let Ok(resp) = api_get_json(&auth.token, "/rotor/stations/dashboard") {
        if let Some(arr) = resp
            .get("result")
            .and_then(|r| r.get("stations"))
            .and_then(|v| v.as_arr())
        {
            for item in arr.iter().take(5) {
                let st = item.get("station");
                let st_type = st.and_then(|s| s.get("id")).and_then(|i| i.get_str("type")).unwrap_or("");
                let st_tag = st.and_then(|s| s.get("id")).and_then(|i| i.get_str("tag")).unwrap_or("");
                let name = st.and_then(|s| s.get_str("name")).unwrap_or("").trim();
                if st_type.is_empty() || st_tag.is_empty() || name.is_empty() || st_tag == "onyourwave" {
                    continue;
                }
                let station_id = format!("{st_type}:{st_tag}");
                let bg_color = st
                    .and_then(|s| s.get("icon"))
                    .and_then(|i| i.get_str("backgroundColor"))
                    .filter(|c| c.starts_with('#'))
                    .unwrap_or(palette[color_idx % palette.len()]);
                color_idx += 1;
                let cov = format_cover_url(
                    st.and_then(|s| s.get("fullImageUrl").or_else(|| s.get("icon").and_then(|i| i.get("imageUrl"))))
                        .and_then(|v| v.as_str())
                );
                orbs.push(obj(vec![
                    ("id", Json::Str(format!("station:{station_id}"))),
                    ("title", Json::Str(name.into())),
                    ("subtitle", Json::Str("Волна".into())),
                    ("mode", Json::Str("station".into())),
                    ("query", Json::Str(station_id)),
                    ("cover_url", Json::Str(cov)),
                    ("color", Json::Str(bg_color.into())),
                ]));
            }
        }
    }

    // Always append quick mood orbs if fewer than 6
    let fallbacks = [
        ("activity:party", "Вечериниться", "Настроение", "station", "activity:party", "#00C896"),
        ("activity:workout", "Бегаю и не устаю", "Занятие", "station", "activity:workout", "#4C7CFF"),
        ("likes", "Мне нравится", "Коллекция", "likes", "", "#FF1F8E"),
        ("chart", "Тренды", "Чарт", "chart", "", "#FF4D00"),
    ];
    for (id, title, sub, mode, query, col) in fallbacks {
        if orbs.len() >= 8 {
            break;
        }
        orbs.push(obj(vec![
            ("id", Json::Str(id.into())),
            ("title", Json::Str(title.into())),
            ("subtitle", Json::Str(sub.into())),
            ("mode", Json::Str(mode.into())),
            ("query", Json::Str(query.into())),
            ("cover_url", Json::Str(String::new())),
            ("color", Json::Str(col.into())),
        ]));
    }

    if let Ok(mut g) = cache.lock() {
        *g = (now, orbs.clone());
    }
    Ok(orbs)
}


static STREAM_BITRATE_CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, u64>>> =
    std::sync::OnceLock::new();

fn record_stream_bitrate(url: &str, kbps: u64) {
    let m = STREAM_BITRATE_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(mut g) = m.lock() {
        if g.len() > 64 {
            g.clear();
        }
        g.insert(url.to_string(), kbps);
    }
}

fn estimate_range_offset(url: &str, target_ms: i64, duration_ms: i64, fallback_kbps: i64) -> usize {
    let dur = duration_ms.max(1);
    let safe_pos = target_ms.clamp(0, dur.saturating_sub(2000)) as u128;
    if let Some(total_bytes) = crate::https::cached_content_length(url) {
        let off = (total_bytes as u128 * safe_pos / (dur as u128)) as usize;
        return off.min(total_bytes.saturating_sub(4096) as usize);
    }
    let kbps = STREAM_BITRATE_CACHE
        .get()
        .and_then(|m| m.lock().ok().and_then(|g| g.get(url).copied()))
        .unwrap_or_else(|| fallback_kbps.clamp(64, 320) as u64);
    ((safe_pos as u64) * kbps / 8) as usize
}

fn resolve_track_stream_url(auth: &YMusicAuth, track_id: &str, quality: MusicQuality) -> Result<String, String> {
    let ep = format!("/tracks/{}/download-info", url_encode(track_id));
    let resp = api_get_json(&auth.token, &ep)?;
    let infos = resp
        .get("result")
        .and_then(|r| r.as_arr())
        .ok_or("Track has no download-info")?;

    let mut choices = infos.iter().filter_map(|info| {
        let codec = info.get_str("codec")?;
        let url = info.get_str("downloadInfoUrl").filter(|u| !u.is_empty())?;
        let bitrate = info.get("bitrateInKbps").and_then(|v| v.as_i64()).unwrap_or(0);
        let rating = if codec.eq_ignore_ascii_case("mp3") {
            quality.mp3_rating(bitrate)
        } else {
            0
        };
        Some((rating, codec, url, bitrate))
    }).collect::<Vec<_>>();
    choices.sort_by_key(|(rating, _, _, _)| std::cmp::Reverse(*rating));

    let auth_hdr = format!("OAuth {}", auth.token);
    let hdrs = [("Authorization", auth_hdr.as_str()), CLIENT_HEADER, LANG_HEADER];
    let mut last_error = String::from("No playable audio stream for track");
    let mut allow_other_codec = None;
    for (rating, codec, url, bitrate) in choices {
        if rating == 0 && !*allow_other_codec.get_or_insert_with(|| {
            bin_exists("ffmpeg") || bin_exists("gst-launch-1.0")
        }) {
            continue;
        }
        match request_bytes(url, None, &hdrs, None, 8, 256 * 1024, None)
            .and_then(|raw| parse_download_info_payload(&raw))
        {
            Ok((host, path, ts, salt)) => {
                let built = build_stream_url(&host, codec, &path, &ts, &salt);
                if bitrate > 0 {
                    record_stream_bitrate(&built, bitrate as u64);
                }
                return Ok(built);
            }
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}


fn read_audio_envelope() -> (f64, f64, f64, f64, f64) {
    let Ok(txt) = fs::read_to_string("/var/run/atrios/ymusic_audio.json") else {
        return (0.0, 0.0, 0.0, 0.0, 0.0);
    };
    let Ok(j) = Json::parse(&txt) else {
        return (0.0, 0.0, 0.0, 0.0, 0.0);
    };
    let b = j.get("b").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let v = j.get("v").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let h = j.get("h").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let e = j.get("e").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let p = j.get("p").and_then(|v| v.as_f64()).unwrap_or(0.0);
    (b, v, h, e, p)
}

fn is_track_liked_live(auth: &YMusicAuth, track_id: &str) -> Option<bool> {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    if track_id.is_empty() {
        return None;
    }
    static LIKES_CACHE: OnceLock<Mutex<(i64, HashSet<String>)>> = OnceLock::new();
    let cache = LIKES_CACHE.get_or_init(|| Mutex::new((0, HashSet::new())));
    let now = now_unix_i64();
    if let Ok(g) = cache.lock() {
        if now - g.0 < 8 && !g.1.is_empty() {
            return Some(g.1.contains(track_id));
        }
    }
    let ep = format!("/users/{}/likes/tracks", auth.uid);
    let resp = api_get_json(&auth.token, &ep).ok()?;
    let arr = resp
        .get("result")
        .and_then(|r| r.get("library"))
        .and_then(|l| l.get("tracks"))
        .and_then(|v| v.as_arr())?;
    let mut set = HashSet::with_capacity(arr.len());
    for item in arr {
        match item.get("id") {
            Some(Json::Str(s)) if !s.is_empty() => { set.insert(s.clone()); }
            Some(Json::Num(n)) => { set.insert(format!("{}", *n as i64)); }
            _ => {}
        }
    }
    let found = set.contains(track_id);
    if let Ok(mut g) = cache.lock() {
        *g = (now, set);
    }
    Some(found)
}

#[allow(dead_code)]
fn invalidate_likes_cache() {
    // Handled via short 8s TTL + immediate local toggle
}

fn api_unlike_track(auth: &YMusicAuth, track_id: &str) -> Result<(), String> {
    let ep = format!("/users/{}/likes/tracks/remove", auth.uid);
    let body = format!("track-ids={}", url_encode(track_id));
    let _ = api_post_form_json(&auth.token, &ep, &body)?;
    Ok(())
}

fn api_like_track(auth: &YMusicAuth, track_id: &str, dislike: bool) -> Result<(), String> {
    let ep = if dislike {
        format!("/users/{}/dislikes/tracks/add-multiple", auth.uid)
    } else {
        format!("/users/{}/likes/tracks/add-multiple", auth.uid)
    };
    let body = format!("track-ids={}", url_encode(track_id));
    let _ = api_post_form_json(&auth.token, &ep, &body)?;
    Ok(())
}


use crate::music_radio::{sync_radio_neighbors, RADIO_PRESETS_MP3, RADIO_PRESET_IDX};
use crate::audio_pipeline::{
    bin_exists, mp3_cache_get, mp3_cache_put, mp3_seek_point,
    send_mp3dec_ctrl, ActivePipeline, FADE_OUT_FOR_SEQ, PENDING_FADE_IN,
};

fn wave_label_for_station(station: &str) -> String {
    let s = station.trim();
    if s.is_empty() || s == "user:onyourwave" {
        return "Под ваш вкус".into();
    }
    match s {
        "mood:calm" | "mood:chill" => "Спокойно".into(),
        "mood:energetic" => "Ритмично и бодро".into(),
        "mood:sad" => "Грустно".into(),
        "mood:happy" => "Весело".into(),
        "mood:love" | "mood:romantic" => "Романтично".into(),
        "activity:party" => "Для вечеринки".into(),
        "activity:run" | "activity:workout" => "Для тренировки".into(),
        "activity:work-background" => "Для работы".into(),
        "activity:sleep" => "Для сна".into(),
        "activity:driving" => "В дорогу".into(),
        _ => {
            if let Some(g) = s.strip_prefix("genre:") {
                let mut chars = g.chars();
                match chars.next() {
                    Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
                    None => "Волна".into(),
                }
            } else if let Some(t) = s.strip_prefix("track:") {
                format!("По треку {t}")
            } else {
                "Моя волна".into()
            }
        }
    }
}


// --- Daemon / Player Loop (Ynison/Sonata-grade async state machine) ---
enum DaemonEvent {
    ModeLoaded {
        gen: u64,
        mode: String,
        station: String,
        batch_id: String,
        start_index: usize,
        res: Result<Vec<TrackInfo>, String>,
    },
    StreamResolved {
        gen: u64,
        track_id: String,
        quality: MusicQuality,
        res: Result<String, String>,
    },
    LikedChecked {
        track_id: String,
        liked: bool,
    },
    WaveAppended {
        batch_id: String,
        tracks: Vec<TrackInfo>,
        auto_play: bool,
    },
    SeekCacheReady {
        gen: u64,
        track_id: String,
        result: Result<(), String>,
    },
    SeekRangeReady {
        gen: u64,
        track_id: String,
        result: Result<String, String>,
    },
}

struct PendingSeek {
    gen: u64,
    track_id: String,
    target_ms: i64,
}

struct PlayerState {
    mode: String,
    active_station: String,
    batch_id: String,
    queue: Vec<TrackInfo>,
    seen_track_ids: Vec<String>,
    wave_refill_inflight: bool,
    ynison_managed: bool,
    current_stream_url: Option<(String, String)>,
    wave_warm_cache: Arc<std::sync::Mutex<Option<(std::time::Instant, String, Vec<TrackInfo>)>>>,
    index: usize,
    pipeline: Option<ActivePipeline>,
    playing_quality: MusicQuality,
    prefetch: Arc<std::sync::Mutex<Option<(String, String)>>>,
    pending_play_at: Option<std::time::Instant>,
    pending_seek: Option<PendingSeek>,
    last_skip_at: Option<std::time::Instant>,
    repeat_one: bool,
    load_gen: Arc<AtomicU64>,
    tx: mpsc::Sender<DaemonEvent>,
    status: YMusicStatus,
}

impl PlayerState {
    fn new(tx: mpsc::Sender<DaemonEvent>) -> Self {
        Self {
            mode: "none".into(),
            active_station: "user:onyourwave".into(),
            batch_id: String::new(),
            queue: Vec::new(),
            seen_track_ids: Vec::new(),
            wave_refill_inflight: false,
            ynison_managed: false,
            current_stream_url: None,
            wave_warm_cache: Arc::new(std::sync::Mutex::new(None)),
            index: 0,
            pipeline: None,
            playing_quality: MusicQuality::load(),
            prefetch: Arc::new(std::sync::Mutex::new(None)),
            pending_play_at: None,
            pending_seek: None,
            last_skip_at: None,
            repeat_one: false,
            load_gen: Arc::new(AtomicU64::new(1)),
            tx,
            status: YMusicStatus::default_idle(),
        }
    }

    fn record_seen_tracks(&mut self, tracks: &[TrackInfo]) {
        for t in tracks {
            if !t.id.is_empty() && !self.seen_track_ids.iter().any(|id| id == &t.id) {
                self.seen_track_ids.push(t.id.clone());
            }
        }
        if self.seen_track_ids.len() > 80 {
            let drop_n = self.seen_track_ids.len() - 80;
            self.seen_track_ids.drain(0..drop_n);
        }
    }

    fn recent_wave_ids(&self) -> Vec<String> {
        let mut ids = self.seen_track_ids.clone();
        for t in &self.queue {
            if !t.id.is_empty() && !ids.iter().any(|id| id == &t.id) {
                ids.push(t.id.clone());
            }
        }
        if ids.len() > 25 {
            ids.drain(0..ids.len() - 25);
        }
        ids
    }

    fn maybe_refill_wave(&mut self, force: bool, auto_play: bool) {
        if !(self.mode == "wave" || self.mode == "station") {
            return;
        }
        if self.wave_refill_inflight && !force {
            return;
        }
        // Keep at least 5 upcoming tracks ready (including for Ynison RADIO so YM app can skip freely)
        let min_ahead = if self.ynison_managed { 4 } else { 3 };
        if !force && self.index + min_ahead < self.queue.len() {
            return;
        }
        let Some(auth) = load_auth() else {
            return;
        };
        self.wave_refill_inflight = true;
        let st = self.active_station.clone();
        let recent = self.recent_wave_ids();
        let tx = self.tx.clone();
        thread::spawn(move || {
            match fetch_rotor_station_with_queue(&auth, &st, &recent) {
                Ok((bid, more)) => {
                    let _ = tx.send(DaemonEvent::WaveAppended {
                        batch_id: bid,
                        tracks: more,
                        auto_play,
                    });
                }
                Err(e) => {
                    eprintln!("[ymusic] Wave refill failed for {st}: {e}");
                    let _ = tx.send(DaemonEvent::WaveAppended {
                        batch_id: String::new(),
                        tracks: Vec::new(),
                        auto_play: false,
                    });
                }
            }
        });
    }

    fn bump_gen(&mut self) -> u64 {
        self.pending_seek = None;
        self.load_gen.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn stop_playback(&mut self) {
        let _ = Command::new("/usr/bin/pkill")
            .args(["-f", "AtriOS-Radio/1.0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        self.bump_gen();
        self.pending_play_at = None;
        if let Some(p) = self.pipeline.take() {
            p.stop();
        }
        self.status.state = "idle".into();
        self.status.started_ts = 0;
        self.status.error = None;
        write_status(&mut self.status);
    }

    fn sync_neighbors_to_status(&mut self) {
        if let Some(nxt) = self.queue.get(self.index + 1) {
            self.status.next_title = nxt.title.clone();
            self.status.next_artist = nxt.artist.clone();
            self.status.next_cover_url = nxt.cover_url.clone();
        } else {
            self.status.next_title.clear();
            self.status.next_artist.clear();
            self.status.next_cover_url.clear();
        }
        // Hard stop at first seen track (index == 0): NEVER wrap around backward!
        self.status.can_prev = self.index > 0;
        self.status.can_next = true;
        let win_start = self.index.saturating_sub(5);
        let win_end = (win_start + 40).min(self.queue.len());
        self.status.queue_ids = self.queue[win_start..win_end]
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<String>>();
        self.status.queue_album_ids = self.queue[win_start..win_end]
            .iter()
            .map(|t| t.album_id.clone())
            .collect::<Vec<String>>();
        self.status.queue_index = self
            .index
            .saturating_sub(win_start)
            .min(self.status.queue_ids.len().saturating_sub(1));
        if self.index > 0 {
            if let Some(prv) = self.queue.get(self.index - 1) {
                self.status.prev_title = prv.title.clone();
                self.status.prev_artist = prv.artist.clone();
                self.status.prev_cover_url = prv.cover_url.clone();
            }
        } else {
            self.status.prev_title.clear();
            self.status.prev_artist.clear();
            self.status.prev_cover_url.clear();
        }
    }

    fn prebuffer_next_in_bg(&self, auth: &YMusicAuth) {
        if let Some(nxt) = self.queue.get(self.index + 1).cloned() {
            let quality = MusicQuality::load();
            let cache_key = quality.cache_key(&nxt.id);
            if mp3_cache_get(&cache_key).is_some() {
                return;
            }
            let pf = self.prefetch.clone();
            let auth_c = auth.clone();
            thread::spawn(move || {
                if let Ok(u) = resolve_track_stream_url(&auth_c, &nxt.id, quality) {
                    if let Ok(mut g) = pf.lock() {
                        *g = Some((cache_key.clone(), u.clone()));
                    }
                    // Pre-download next track MP3 into RAM cache (like Yandex Music mobile) for <40ms skip!
                    if let Ok(bytes) = request_bytes(&u, None, &[], None, 25, 16 * 1024 * 1024, None) {
                        mp3_cache_put(cache_key, bytes);
                    }
                }
            });
        }
    }

    fn finish_starting_pipeline(&mut self, track: &TrackInfo, auth: &YMusicAuth, pipe_res: Result<ActivePipeline, String>) {
        match pipe_res {
            Ok(pipe) => {
                let has_audio = pipe.has_audio();
                self.pipeline = Some(pipe);
                self.status.state = if has_audio { "playing" } else { "loading" }.into();
                self.status.position_ms = 0;
                self.status.started_ts = if has_audio { now_unix_ms() } else { 0 };
                self.status.error = None;
                write_status(&mut self.status);
                println!("[ymusic] Playing: {} — {}", track.artist, track.title);
                // Only prebuffer next track when current track is already in RAM cache so we don't
        // contend with the active track download / Range seek over Wi-Fi.
        let cur_key = self.playing_quality.cache_key(&track.id);
        if mp3_cache_get(&cur_key).is_some() {
            self.prebuffer_next_in_bg(auth);
        }
                if self.mode == "wave" || self.mode == "station" {
                    let auth_c = auth.clone();
                    let st = self.active_station.clone();
                    let bid = self.batch_id.clone();
                    let tid = track.id.clone();
                    thread::spawn(move || {
                        send_rotor_feedback_station(&auth_c, &st, &bid, "trackStarted", Some(&tid), None);
                    });
                }
                // Background live liked check (never blocks bt-control or command loop!)
                let auth_l = auth.clone();
                let tid_l = track.id.clone();
                let tx_l = self.tx.clone();
                thread::spawn(move || {
                    if let Some(liked) = is_track_liked_live(&auth_l, &tid_l) {
                        let _ = tx_l.send(DaemonEvent::LikedChecked { track_id: tid_l, liked });
                    }
                });
            }
            Err(e) => {
                eprintln!("[ymusic] Playback error: {e}");
                self.status.state = "error".into();
                self.status.started_ts = 0;
                self.status.error = Some(e);
                write_status(&mut self.status);
            }
        }
    }

    fn start_current_track(&mut self) {
        let gen = self.bump_gen();
        FADE_OUT_FOR_SEQ.store(0, Ordering::SeqCst);
        self.pending_play_at = None;
        if let Some(p) = self.pipeline.take() {
            p.stop();
        }
        let Some(auth) = load_auth() else {
            self.status.logged_in = false;
            self.status.state = "error".into();
            self.status.error = Some("Not logged in to Yandex Music".into());
            write_status(&mut self.status);
            return;
        };
        let Some(track) = self.queue.get(self.index).cloned() else {
            self.status.state = "idle".into();
            write_status(&mut self.status);
            return;
        };
        self.status.logged_in = true;
        self.status.uid = auth.uid;
        self.status.login = auth.login.clone();
        self.status.display_name = auth.display_name.clone();
        self.status.avatar_url = auth.avatar_url.clone();
        self.status.mode = self.mode.clone();
        self.status.state = "loading".into();
        self.status.track_id = track.id.clone();
        self.status.title = track.title.clone();
        self.status.artist = track.artist.clone();
        self.status.album = track.album.clone();
        self.status.cover_url = track.cover_url.clone();
        self.sync_neighbors_to_status();
        self.status.duration_ms = track.duration_ms;
        self.status.position_ms = 0;
        self.status.started_ts = 0;
        self.status.liked = track.liked;
        self.status.error = None;
        write_status(&mut self.status);

        let quality = MusicQuality::load();
        self.playing_quality = quality;
        let cache_key = quality.cache_key(&track.id);
        // Fast path: already in RAM cache (prev OR pre-buffered next track) -> instant <30ms start!
        if let Some(cached) = mp3_cache_get(&cache_key) {
            let res = ActivePipeline::spawn_from_ram(cached);
            self.finish_starting_pipeline(&track, &auth, res);
            return;
        }

        // Fast path 2: stream URL already prefetched -> spawn immediately!
        let cached_url = self.prefetch.lock().ok().and_then(|mut g| {
            if g.as_ref().is_some_and(|(key, _)| key == &cache_key) {
                g.take().map(|(_, u)| u)
            } else {
                None
            }
        });
        if let Some(url) = cached_url {
            self.current_stream_url = Some((cache_key.clone(), url.clone()));
            let res = ActivePipeline::spawn_with_cache(&cache_key, &url);
            self.finish_starting_pipeline(&track, &auth, res);
            return;
        }

        // Async path: resolve stream URL on background thread so pause/next/prev are NEVER blocked!
        let tx = self.tx.clone();
        let tid = track.id.clone();
        thread::spawn(move || {
            let res = resolve_track_stream_url(&auth, &tid, quality);
            let _ = tx.send(DaemonEvent::StreamResolved { gen, track_id: tid, quality, res });
        });
    }

    fn warm_my_wave_in_bg(&self) {
        let Some(auth) = load_auth() else {
            return;
        };
        let cache = self.wave_warm_cache.clone();
        let pf = self.prefetch.clone();
        thread::spawn(move || {
            if let Ok((bid, tracks)) = fetch_my_wave(&auth, None) {
                if let Some(first) = tracks.first().cloned() {
                    let quality = MusicQuality::load();
                    let cache_key = quality.cache_key(&first.id);
                    if let Ok(u) = resolve_track_stream_url(&auth, &first.id, quality) {
                        if let Ok(mut g) = pf.lock() {
                            *g = Some((cache_key.clone(), u.clone()));
                        }
                        if let Ok(bytes) = request_bytes(&u, None, &[], None, 15, 16 * 1024 * 1024, None) {
                            mp3_cache_put(cache_key, bytes);
                        }
                    }
                }
                if let Ok(mut g) = cache.lock() {
                    *g = Some((std::time::Instant::now(), bid, tracks));
                }
                println!("[ymusic] Pre-warmed My Wave batch + first track in RAM");
            }
        });
    }

fn stream_http_radio(
    url: &str,
    cancelled: &dyn Fn() -> bool,
    on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    let mut cur_url = url.to_string();
    for _hop in 0..=5 {
        if cancelled() {
            return Err("cancelled".into());
        }
        if cur_url.starts_with("https://") {
            return crate::https::https_stream(
                &cur_url,
                "GET",
                None,
                &[("User-Agent", "AtriOS-Radio/1.0"), ("Icy-MetaData", "0")],
                None,
                86_400,
                usize::MAX,
                Some(&cancelled),
                |chunk| on_chunk(chunk),
            );
        }
        let rest = cur_url.strip_prefix("http://").ok_or("not http")?;
        let (host_port, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let (host, port) = match host_port.rsplit_once(':') {
            Some((h, p)) => (h, p.parse::<u16>().unwrap_or(80)),
            None => (host_port, 80),
        };
        let mut tcp = TcpStream::connect((host, port)).map_err(|e| format!("tcp: {e}"))?;
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(5)));
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {host_port}\r\nUser-Agent: AtriOS-Radio/1.0\r\nIcy-MetaData: 0\r\nConnection: close\r\n\r\n"
        );
        tcp.write_all(req.as_bytes()).map_err(|e| format!("req: {e}"))?;
        tcp.flush().map_err(|e| format!("flush: {e}"))?;
        let mut hdr = Vec::with_capacity(1024);
        let mut buf = [0u8; 4096];
        let body_start = loop {
            if cancelled() {
                return Err("cancelled".into());
            }
            match tcp.read(&mut buf) {
                Ok(0) => return Err("EOF before headers".into()),
                Ok(n) => {
                    hdr.extend_from_slice(&buf[..n]);
                    if let Some(pos) = hdr.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                    if hdr.len() > 16384 {
                        return Err("headers too large".into());
                    }
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
                Err(e) => return Err(format!("hdr read: {e}")),
            }
        };
        let hdr_text = String::from_utf8_lossy(&hdr[..body_start]);
        let status_line = hdr_text.lines().next().unwrap_or("");
        let code: u16 = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(200);
        if matches!(code, 301 | 302 | 303 | 307 | 308) {
            if let Some(loc) = hdr_text.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.trim().eq_ignore_ascii_case("location") {
                    Some(v.trim().to_string())
                } else {
                    None
                }
            }) {
                cur_url = loc;
                continue;
            }
            return Err(format!("redirect {code} missing Location"));
        }
        if body_start < hdr.len() {
            on_chunk(&hdr[body_start..])?;
        }
        while !cancelled() {
            match tcp.read(&mut buf) {
                Ok(0) => return Ok(()),
                Ok(n) => on_chunk(&buf[..n])?,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
                Err(e) => return Err(format!("read: {e}")),
            }
        }
        return Ok(());
    }
    Err("too many redirects".into())
}

fn spawn_pure_rust_radio(url: String, load_gen: Arc<AtomicU64>, gen: u64) {
    thread::spawn(move || {
        use std::io::Write;
        let mut dec = match Command::new("/usr/bin/atri-mp3dec")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(_) => return,
        };
        let dec_out = match dec.stdout.take() {
            Some(o) => o,
            None => {
                let _ = dec.kill();
                let _ = dec.wait();
                return;
            }
        };
        let mut aplay = match Command::new("/usr/bin/aplay")
            .args(["-q", "-D", "default", "-t", "raw", "-f", "S16_LE", "-r", "44100", "-c", "2"])
            .stdin(dec_out)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(_) => {
                let _ = dec.kill();
                let _ = dec.wait();
                return;
            }
        };
        let Some(mut dec_in) = dec.stdin.take() else {
            let _ = dec.kill();
            let _ = aplay.kill();
            let _ = dec.wait();
            let _ = aplay.wait();
            return;
        };
        let cancelled = || load_gen.load(Ordering::SeqCst) != gen;
        let mut write_chunk = |chunk: &[u8]| -> Result<(), String> {
            if cancelled() {
                return Err("cancelled".into());
            }
            dec_in.write_all(chunk).map_err(|e| format!("dec write: {e}"))?;
            Ok(())
        };
        let res = if url.starts_with("https://") {
            crate::https::https_stream(
                &url,
                "GET",
                None,
                &[("User-Agent", "AtriOS-Radio/1.0"), ("Icy-MetaData", "0")],
                None,
                86_400,
                usize::MAX,
                Some(&cancelled),
                |chunk| write_chunk(chunk),
            )
        } else {
            Self::stream_http_radio(&url, &cancelled, &mut write_chunk)
        };
        if let Err(e) = res {
            if e != "cancelled" {
                eprintln!("[ymusic] radio stream ended: {e}");
            }
        }
        drop(dec_in);
        let _ = dec.kill();
        let _ = aplay.kill();
        let _ = dec.wait();
        let _ = aplay.wait();
    });
}

    // pure-Rust radio
}

impl PlayerState {
    fn load_mode(&mut self, mode: &str, query: Option<&str>) {
        self.ynison_managed = false;
        let gen = self.bump_gen();
        self.pending_play_at = None;
        if let Some(p) = self.pipeline.take() {
            p.stop();
        }
        // Always stop any previous standalone radio stream before switching modes.
        let _ = Command::new("/usr/bin/pkill")
            .args(["-f", "AtriOS-Radio/1.0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        // Native Internet Radio mode (never requires Yandex Music login, never hijacks Ynison!)
        if mode == "radio" {
            let raw_url = query.unwrap_or("").trim();
            // Match preset index if URL matches a known station; atri-mp3dec now decodes both MP3 and ADTS AAC/AAC+ natively.
            let idx = RADIO_PRESETS_MP3.iter().position(|(_, u)| *u == raw_url).unwrap_or(0);
            let url = if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
                raw_url
            } else {
                RADIO_PRESETS_MP3[idx].1
            };
            RADIO_PRESET_IDX.store(idx, Ordering::SeqCst);
            Self::spawn_pure_rust_radio(url.to_string(), Arc::clone(&self.load_gen), gen);
            self.mode = "radio".into();
            self.queue.clear();
            self.batch_id.clear();
            self.index = 0;
            self.current_stream_url = None;
            self.status.mode = "radio".into();
            self.status.state = "playing".into();
            self.status.station.clear();
            self.status.wave_label.clear();
            self.status.wave_seed_title.clear();
            self.status.track_id.clear();
            self.status.album.clear();
            self.status.cover_url.clear();
            self.status.prev_cover_url.clear();
            self.status.next_cover_url.clear();
            self.status.queue_ids.clear();
            self.status.queue_index = 0;
            self.status.liked = false;
            self.status.duration_ms = 0;
            self.status.position_ms = 0;
            self.status.started_ts = now_unix_ms();
            self.status.error = None;
            sync_radio_neighbors(&mut self.status, idx);
            write_status(&mut self.status);
            return;
        }
        let Some(auth) = load_auth() else {
            self.status.logged_in = false;
            self.status.state = "error".into();
            self.status.error = Some("Not logged in to Yandex Music".into());
            write_status(&mut self.status);
            return;
        };
        // Ultra-fast path: consume pre-warmed My Wave batch (<15 min old) for instant <50ms playback!
        if mode == "wave" {
            let warm = self.wave_warm_cache.lock().ok().and_then(|mut g| {
                let fresh = g
                    .as_ref()
                    .map(|(ts, _, tr)| ts.elapsed() < Duration::from_secs(900) && !tr.is_empty())
                    .unwrap_or(false);
                if fresh { g.take() } else { None }
            });
            if let Some((_, bid, tracks)) = warm {
                let auth_fb = auth.clone();
                let bid_fb = bid.clone();
                thread::spawn(move || {
                    send_rotor_feedback(&auth_fb, &bid_fb, "radioStarted", None, None);
                });
                self.mode = "wave".into();
                self.active_station = "user:onyourwave".into();
                self.status.station = "user:onyourwave".into();
                self.status.wave_label = wave_label_for_station("user:onyourwave");
                self.status.wave_seed_title.clear();
                self.batch_id = bid;
                self.wave_refill_inflight = false;
                self.seen_track_ids.clear();
                self.record_seen_tracks(&tracks);
                self.queue = tracks;
                self.index = 0;
                self.start_current_track();
                self.maybe_refill_wave(false, false);
                return;
            }
        }
        if mode == "station" {
            let st_now = query.unwrap_or("user:onyourwave").trim();
            self.active_station = st_now.into();
            self.status.station = st_now.into();
            self.status.wave_label = wave_label_for_station(st_now);
            if !st_now.starts_with("track:") {
                self.status.wave_seed_title.clear();
            }
            if let Ok(mut g) = self.wave_warm_cache.lock() {
                *g = None;
            }
        }
        self.mode = mode.into();
        self.status.mode = mode.into();
        self.status.state = "loading".into();
        self.status.started_ts = 0;
        self.status.error = None;
        write_status(&mut self.status);

        let mode_s = mode.to_string();
        let query_s = query.map(|q| q.to_string());
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut batch_id = String::new();
            let mut station = "user:onyourwave".to_string();
            let mut start_index: usize = 0;
            let res = match mode_s.as_str() {
                "wave" => fetch_my_wave(&auth, None).map(|(bid, tr)| {
                    batch_id = bid.clone();
                    let auth_fb = auth.clone();
                    let bid_fb = bid.clone();
                    thread::spawn(move || {
                        send_rotor_feedback(&auth_fb, &bid_fb, "radioStarted", None, None);
                    });
                    tr
                }),
                "likes" => fetch_likes(&auth),
                "chart" => fetch_chart(&auth),
                "station" => {
                    let st = query_s.as_deref().unwrap_or("user:onyourwave");
                    station = st.to_string();
                    fetch_rotor_station(&auth, st, None).map(|(bid, tr)| {
                        batch_id = bid.clone();
                        let auth_fb = auth.clone();
                        let st_fb = st.to_string();
                        let bid_fb = bid.clone();
                        thread::spawn(move || {
                            send_rotor_feedback_station(&auth_fb, &st_fb, &bid_fb, "radioStarted", None, None);
                        });
                        tr
                    })
                }
                "playlist" => fetch_user_playlist(&auth, query_s.as_deref().unwrap_or("")),
                "queue" => fetch_remote_queue(&auth, query_s.as_deref().unwrap_or("")).map(|(tr, idx)| {
                    start_index = idx;
                    tr
                }),
                "search" => fetch_search(&auth, query_s.as_deref().unwrap_or("")),
                "track" => fetch_single_track(&auth, query_s.as_deref().unwrap_or("")),
                "album" => fetch_album_tracks(&auth, query_s.as_deref().unwrap_or("")),
                _ => Err(format!("Unsupported mode: {mode_s}")),
            };
            let _ = tx.send(DaemonEvent::ModeLoaded { gen, mode: mode_s, station, batch_id, start_index, res });
        });
    }

    fn handle_event(&mut self, ev: DaemonEvent) {
        let cur_gen = self.load_gen.load(Ordering::SeqCst);
        match ev {
            DaemonEvent::ModeLoaded { gen, mode, station, batch_id, start_index, res } => {
                if gen != cur_gen {
                    return; // Stale load superseded by pause/next/new mode!
                }
                match res {
                    Ok(tracks) => {
                        let start_paused = mode == "ynison_paused"
                            || mode == "wave_paused"
                            || mode == "station_paused";
                        self.mode = match mode.as_str() {
                            "ynison_paused" => "ynison".into(),
                            "wave_paused" => "wave".into(),
                            "station_paused" => "station".into(),
                            _ => mode,
                        };
                        self.status.station = station.clone();
                        self.status.wave_label = wave_label_for_station(&station);
                        if !station.starts_with("track:") { self.status.wave_seed_title.clear(); }
                        self.active_station = station;
                        if !batch_id.is_empty() {
                            self.batch_id = batch_id;
                        }
                        self.wave_refill_inflight = false;
                        self.seen_track_ids.clear();
                        self.record_seen_tracks(&tracks);
                        self.queue = tracks;
                        self.index = start_index.min(self.queue.len().saturating_sub(1));
                        if start_paused {
                            self.preview_current_track();
                        } else {
                            self.start_current_track();
                        }
                        self.maybe_refill_wave(false, false);
                    }
                    Err(e) => {
                        eprintln!("[ymusic] Load {mode} failed: {e}");
                        self.status.state = "error".into();
                        self.status.error = Some(e);
                        write_status(&mut self.status);
                    }
                }
            }
            DaemonEvent::StreamResolved { gen, track_id, quality, res } => {
                if gen != cur_gen {
                    return; // User paused or skipped while URL was resolving!
                }
                if self.pending_seek.as_ref().is_some_and(|p| p.gen == gen && p.track_id == track_id) {
                    return; // SeekCacheReady is already fetching to start at the requested offset!
                }
                let Some(auth) = load_auth() else { return; };
                let Some(track) = self.queue.get(self.index).cloned() else { return; };
                if track.id != track_id {
                    return;
                }
                let cache_key = quality.cache_key(&track.id);
                let pipe_res = res.and_then(|url| {
                    self.current_stream_url = Some((cache_key.clone(), url.clone()));
                    ActivePipeline::spawn_with_cache(&cache_key, &url)
                });
                self.finish_starting_pipeline(&track, &auth, pipe_res);
            }
            DaemonEvent::SeekCacheReady { gen, track_id, result } => {
                let current = self.queue.get(self.index).is_some_and(|t| t.id == track_id);
                if !current || !self.pending_seek.as_ref()
                    .is_some_and(|p| p.gen == gen && p.track_id == track_id)
                {
                    return;
                }
                let Some(pending) = self.pending_seek.take() else { return; };
                let target = pending.target_ms;
                let applied = result.and_then(|()| self.seek_to_cached(target)).and_then(|ready| {
                    if ready { Ok(()) } else { Err("Track was evicted before seeking".into()) }
                });
                if let Err(error) = applied {
                    self.status.seek_state = "failed".into();
                    self.report_seek_error(error);
                }
            }
            DaemonEvent::SeekRangeReady { gen, track_id, result } => {
                let current = self.queue.get(self.index).is_some_and(|t| t.id == track_id);
                if !current || !self.pending_seek.as_ref()
                    .is_some_and(|p| p.gen == gen && p.track_id == track_id)
                {
                    return;
                }
                let Some(pending) = self.pending_seek.take() else { return; };
                let target = pending.target_ms;
                match result {
                    Ok(url) => {
                        let cache_key = self.playing_quality.cache_key(&track_id);
                        self.current_stream_url = Some((cache_key, url.clone()));
                        let est_offset = estimate_range_offset(&url, target, self.status.duration_ms, self.playing_quality.approx_bitrate_kbps());
                        let paused = self.pipeline.as_ref().map_or(self.status.state == "paused", |p| p.paused);
                        self.bump_gen();
                        self.pending_play_at = None;
                        if let Some(pipe) = self.pipeline.take() {
                            pipe.stop_fast();
                        }
                        match ActivePipeline::spawn_range_stream(&url, est_offset) {
                            Ok(mut pipe) => {
                                if paused {
                                    pipe.set_paused(true);
                                }
                                self.pipeline = Some(pipe);
                                self.status.position_ms = target;
                                self.status.started_ts = 0;
                                self.status.state = if paused { "paused" } else { "loading" }.into();
                                self.status.error = None;
                                self.status.seek_state = "applied".into();
                                write_status(&mut self.status);
                                println!("[ymusic] Applied async Quasar HTTP Range seek to {target} ms");
                            }
                            Err(error) => {
                                self.status.seek_state = "failed".into();
                                self.report_seek_error(error);
                            }
                        }
                    }
                    Err(error) => {
                        self.status.seek_state = "failed".into();
                        self.report_seek_error(error);
                    }
                }
            }
            DaemonEvent::LikedChecked { track_id, liked } => {
                if self.status.track_id == track_id && self.status.liked != liked {
                    if let Some(cur) = self.queue.get_mut(self.index) {
                        if cur.id == track_id {
                            cur.liked = liked;
                        }
                    }
                    self.status.liked = liked;
                    write_status(&mut self.status);
                }
            }
            DaemonEvent::WaveAppended { batch_id, tracks, auto_play } => {
                self.wave_refill_inflight = false;
                if !tracks.is_empty() {
                    if !batch_id.is_empty() {
                        self.batch_id = batch_id;
                    }
                    let was_empty = self.queue.is_empty();
                    let prev_len = self.queue.len();
                    let mut fresh: Vec<TrackInfo> = Vec::new();
                    for t in &tracks {
                        let in_q = self.queue.iter().any(|q| q.id == t.id)
                            || fresh.iter().any(|q| q.id == t.id);
                        let seen = self.seen_track_ids.iter().any(|id| id == &t.id);
                        if !in_q && !seen {
                            fresh.push(t.clone());
                        }
                    }
                    if fresh.is_empty() {
                        // Fallback: allow tracks not currently in the active queue so playback never stalls
                        for t in &tracks {
                            if !self.queue.iter().any(|q| q.id == t.id)
                                && !fresh.iter().any(|q| q.id == t.id)
                            {
                                fresh.push(t.clone());
                            }
                        }
                    }
                    if !fresh.is_empty() {
                        self.record_seen_tracks(&fresh);
                        self.queue.extend(fresh);
                        self.sync_neighbors_to_status();
                        if auto_play {
                            if !was_empty && self.index + 1 >= prev_len && self.index + 1 < self.queue.len() {
                                self.index += 1;
                                self.start_current_track();
                            } else if was_empty || self.status.state == "loading" {
                                self.start_current_track();
                            } else {
                                write_status(&mut self.status);
                            }
                        } else {
                            write_status(&mut self.status);
                        }
                    }
                }
            }
        }
    }

    fn preview_current_track(&mut self) {
        self.bump_gen();
        if let Some(p) = self.pipeline.take() {
            p.stop();
        }
        let Some(track) = self.queue.get(self.index).cloned() else {
            return;
        };
        if let Some(auth) = load_auth() {
            self.status.logged_in = true;
            self.status.uid = auth.uid;
            self.status.login = auth.login;
            self.status.display_name = auth.display_name;
            self.status.avatar_url = auth.avatar_url;
        }
        self.status.mode = if self.mode == "none" { "wave".into() } else { self.mode.clone() };
        self.status.state = "paused".into();
        self.status.track_id = track.id;
        self.status.title = track.title;
        self.status.artist = track.artist;
        self.status.album = track.album;
        self.status.cover_url = track.cover_url;
        self.sync_neighbors_to_status();
        self.status.duration_ms = track.duration_ms;
        self.status.position_ms = 0;
        self.status.started_ts = 0;
        self.status.liked = track.liked;
        self.status.error = None;
        write_status(&mut self.status);
    }

    fn next_track(&mut self, skipped: bool) {
        if self.mode == "radio" {
            let n = RADIO_PRESETS_MP3.len();
            let next = (RADIO_PRESET_IDX.load(Ordering::SeqCst) + 1) % n;
            let url = RADIO_PRESETS_MP3[next].1;
            self.load_mode("radio", Some(url));
            return;
        }
        // Natural end-of-track uses smooth crossfade; manual skip ("далее") is instant.
        PENDING_FADE_IN.store(!skipped, Ordering::SeqCst);
        let should_play = !skipped
            || self.pending_play_at.is_some()
            || self.status.state == "loading"
            || self.pipeline.as_ref().map(|p| !p.paused).unwrap_or(false);
        if let Some(auth) = load_auth() {
            if self.mode == "wave" || self.mode == "station" {
                if let Some(cur) = self.queue.get(self.index).cloned() {
                    let st = self.active_station.clone();
                    let bid = self.batch_id.clone();
                    let kind = if skipped { "skip" } else { "trackFinished" };
                    let played_ms = if self.status.started_ts > 0 && self.status.state == "playing" {
                        self.status.position_ms + (now_unix_ms() - self.status.started_ts).max(0)
                    } else if !skipped && cur.duration_ms > 0 {
                        cur.duration_ms
                    } else {
                        self.status.position_ms
                    };
                    let played_sec = (played_ms as f64 / 1000.0).max(0.0);
                    thread::spawn(move || {
                        send_rotor_feedback_station(&auth, &st, &bid, kind, Some(&cur.id), Some(played_sec));
                    });
                }
            }
        }
        if self.queue.is_empty() {
            self.load_mode("wave", None);
            return;
        }
        if self.index + 1 < self.queue.len() {
            self.index += 1;
            // Keep up to 20 seen/played tracks in history so user can swipe back/forward freely
            if self.index > 20 {
                let drop_n = self.index - 20;
                self.queue.drain(0..drop_n);
                self.index -= drop_n;
            }
            // Proactively replenish My Wave / Station near queue tail (with 25-track dedup history)
            self.maybe_refill_wave(false, false);
            if should_play {
                self.start_current_track();
            } else {
                self.preview_current_track();
            }
            return;
        }
        if self.mode == "wave" || self.mode == "station" || self.mode == "none" {
            if self.mode == "none" || self.queue.is_empty() {
                self.load_mode("wave", None);
            } else {
                // At tail of wave/station: fetch fresh deduplicated batch and advance into it
                self.status.state = "loading".into();
                write_status(&mut self.status);
                self.maybe_refill_wave(true, should_play);
            }
            return;
        } else if !self.queue.is_empty() {
            self.index = 0;
            if should_play {
                self.start_current_track();
            } else {
                self.preview_current_track();
            }
            return;
        }
        self.stop_playback();
    }

    fn prev_track(&mut self) {
        if self.mode == "radio" {
            let n = RADIO_PRESETS_MP3.len();
            let cur = RADIO_PRESET_IDX.load(Ordering::SeqCst);
            let prev = (cur + n - 1) % n;
            let url = RADIO_PRESETS_MP3[prev].1;
            self.load_mode("radio", Some(url));
            return;
        }
        PENDING_FADE_IN.store(false, Ordering::SeqCst);
        // Hard stop at first seen track (index == 0): cannot go back further!
        if self.queue.is_empty() || self.index == 0 {
            self.sync_neighbors_to_status();
            write_status(&mut self.status);
            return;
        }
        let should_play = self.pending_play_at.is_some()
            || self.status.state == "loading"
            || self.pipeline.as_ref().map(|p| !p.paused).unwrap_or(false);
        self.index -= 1;
        if should_play {
            self.start_current_track();
        } else {
            self.preview_current_track();
        }
    }

    fn report_seek_error(&mut self, error: String) {
        eprintln!("[ymusic] {error}");
        if self.pipeline.is_none() && self.status.state != "paused" {
            self.status.state = "error".into();
            self.status.started_ts = 0;
        }
        self.status.error = Some(error);
        write_status(&mut self.status);
    }

    fn seek_to_cached(&mut self, target_ms: i64) -> Result<bool, String> {
        let Some(track) = self.queue.get(self.index) else {
            return Ok(false);
        };
        let Some(bytes) = mp3_cache_get(&self.playing_quality.cache_key(&track.id)) else {
            return Ok(false);
        };
        let point = mp3_seek_point(&bytes, target_ms).ok_or("No valid MP3 frame for seek")?;
        let position = point.position_ms;
        let paused = self.pipeline.as_ref().map_or(self.status.state == "paused", |p| p.paused);
        self.bump_gen();
        self.pending_play_at = None;
        if let Some(pipe) = self.pipeline.take() {
            pipe.stop_fast();
        }
        let mut pipe = ActivePipeline::spawn_from_ram_at(bytes, point)?;
        if paused {
            pipe.set_paused(true);
        }
        self.pipeline = Some(pipe);
        self.status.position_ms = position;
        self.status.started_ts = 0;
        self.status.state = if paused { "paused" } else { "loading" }.into();
        self.status.error = None;
        self.status.seek_state = "applied".into();
        write_status(&mut self.status);
        println!("[ymusic] Applied seek to {position} ms");
        Ok(true)
    }

    fn seek_to(&mut self, target_ms: i64, seek_id: &str) {
        if !seek_id.is_empty() && self.status.seek_id == seek_id {
            return;
        }
        let Some(track) = self.queue.get(self.index) else { return };
        if track.duration_ms <= 0
            || track.id != self.status.track_id
            || !matches!(self.status.state.as_str(), "playing" | "paused" | "loading")
        {
            return;
        }
        let target = target_ms.clamp(0, track.duration_ms.saturating_sub(1));
        let track_id = track.id.clone();
        self.status.seek_id = seek_id.into();
        self.status.seek_state = "pending".into();
        self.status.error = None;
        match self.seek_to_cached(target) {
            Ok(true) => return,
            Err(error) => {
                self.status.seek_state = "failed".into();
                self.report_seek_error(error);
                return;
            }
            Ok(false) => {}
        }
        // Quasar-style HTTP Range streaming seek when track isn't cached in RAM yet (or >18MB):
        let cache_key_now = self.playing_quality.cache_key(&track_id);
        if let Some((_, stream_url)) = self
            .current_stream_url
            .as_ref()
            .filter(|(k, _)| k == &cache_key_now)
            .cloned()
        {
            let est_offset = estimate_range_offset(&stream_url, target, self.status.duration_ms, self.playing_quality.approx_bitrate_kbps());
            let paused = self.pipeline.as_ref().map_or(self.status.state == "paused", |p| p.paused);
            self.bump_gen();
            self.pending_play_at = None;
            if let Some(pipe) = self.pipeline.take() {
                pipe.stop_fast();
            }
            match ActivePipeline::spawn_range_stream(&stream_url, est_offset) {
                Ok(mut pipe) => {
                    if paused {
                        pipe.set_paused(true);
                    }
                    self.pipeline = Some(pipe);
                    self.status.position_ms = target;
                    self.status.started_ts = 0;
                    self.status.state = if paused { "paused" } else { "loading" }.into();
                    self.status.error = None;
                    self.status.seek_state = "applied".into();
                    write_status(&mut self.status);
                    println!("[ymusic] Applied Quasar HTTP Range seek to {target} ms (offset={est_offset})");
                    return;
                }
                Err(e) => {
                    eprintln!("[ymusic] Range seek fallback to cache download: {e}");
                }
            }
        }
        write_status(&mut self.status);
        let gen = self.load_gen.load(Ordering::SeqCst);
        if let Some(pending) = self.pending_seek.as_mut() {
            if pending.gen == gen && pending.track_id == track_id {
                pending.target_ms = target;
                return;
            }
        }
        let Some(auth) = load_auth() else {
            self.status.seek_state = "failed".into();
            self.report_seek_error("Yandex Music session unavailable".into());
            return;
        };
        self.pending_seek = Some(PendingSeek { gen, track_id: track_id.clone(), target_ms: target });
        let quality = self.playing_quality;
        let cache_key = quality.cache_key(&track_id);
        let tx = self.tx.clone();
        let load_gen = self.load_gen.clone();
        thread::spawn(move || {
            let cancelled = || load_gen.load(Ordering::SeqCst) != gen;
            if mp3_cache_get(&cache_key).is_some() {
                if !cancelled() {
                    let _ = tx.send(DaemonEvent::SeekCacheReady { gen, track_id, result: Ok(()) });
                }
                return;
            }
            // Quasar-style instant URL resolve -> HTTP Range stream (no 500ms sleep, no full MP3 download!)
            let result = resolve_track_stream_url(&auth, &track_id, quality);
            if !cancelled() {
                let _ = tx.send(DaemonEvent::SeekRangeReady { gen, track_id, result });
            }
        });
    }

    fn handle_command(&mut self, line: &str) {
        let cmd = line.trim();
        if cmd == "play:wave" {
            crate::ynison::mark_local_playback();
            self.load_mode("wave", None);
        } else if cmd == "play:likes" {
            crate::ynison::mark_local_playback();
            self.load_mode("likes", None);
        } else if cmd == "play:chart" {
            crate::ynison::mark_local_playback();
            self.load_mode("chart", None);
        } else if let Some(st) = cmd.strip_prefix("play:station:") {
            crate::ynison::mark_local_playback();
            self.load_mode("station", Some(st));
        } else if let Some(pl) = cmd.strip_prefix("play:playlist:") {
            crate::ynison::mark_local_playback();
            self.load_mode("playlist", Some(pl));
        } else if let Some(tid) = cmd.strip_prefix("play:track:") {
            crate::ynison::mark_local_playback();
            self.load_mode("track", Some(tid));
        } else if let Some(aid) = cmd.strip_prefix("play:album:") {
            crate::ynison::mark_local_playback();
            self.load_mode("album", Some(aid));
        } else if let Some(url) = cmd.strip_prefix("play:radio:") {
            self.load_mode("radio", Some(url));
        } else if let Some(q) = cmd.strip_prefix("play:search:") {
            crate::ynison::mark_local_playback();
            self.load_mode("search", Some(q));
        } else if cmd == "pause" {
            self.pending_play_at = None;
            let _ = Command::new("/usr/bin/pkill")
                .args(["-f", "AtriOS-Radio/1.0"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if self.mode == "radio" || (self.status.state == "loading" && self.pipeline.is_none()) {
                self.bump_gen();
            }
            if let Some(ref mut p) = self.pipeline {
                // Always emit pause control even if locally flagged paused so an out-of-sync
                // decoder daemon (e.g. missed datagram or restart) is guaranteed to halt.
                p.set_paused(true);
            }
            if self.status.started_ts > 0 {
                let now_ms = now_unix_ms();
                let start_ms = if self.status.started_ts > 10_000_000_000 { self.status.started_ts } else { self.status.started_ts * 1000 };
                let elapsed = (now_ms - start_ms).max(0);
                self.status.position_ms = (self.status.position_ms + elapsed).clamp(0, self.status.duration_ms.max(0));
                self.status.started_ts = 0;
            }
            self.status.state = "paused".into();
            write_status(&mut self.status);
        } else if cmd == "play" || cmd == "resume" {
            if self.mode == "radio" {
                let idx = RADIO_PRESET_IDX.load(Ordering::SeqCst) % RADIO_PRESETS_MP3.len();
                let url = RADIO_PRESETS_MP3[idx].1;
                self.load_mode("radio", Some(url));
                return;
            }
            if let Some(ref mut p) = self.pipeline {
                if p.paused || self.status.state == "paused" {
                    p.set_paused(false);
                    let has_audio = p.has_audio();
                    self.status.started_ts = if has_audio { now_unix_ms() } else { 0 };
                    self.status.state = if has_audio { "playing" } else { "loading" }.into();
                    write_status(&mut self.status);
                }
            } else if !self.queue.is_empty() {
                self.start_current_track();
            } else if load_auth().is_some() {
                let m = if matches!(self.mode.as_str(), "likes" | "chart") { self.mode.clone() } else { "wave".into() };
                self.load_mode(&m, None);
            }
        } else if cmd == "toggle" {
            let is_paused = self.status.state != "playing" && self.status.state != "loading";
            if is_paused {
                self.handle_command("play");
            } else {
                self.handle_command("pause");
            }
        } else if let Some(remote) = cmd.strip_prefix("seek_remote:") {
            if let Some((track_id, ms)) = remote.rsplit_once(':') {
                if track_id == self.status.track_id {
                    if let Ok(ms) = ms.parse() {
                        self.seek_to(ms, "");
                    }
                }
            }
        } else if let Some(tagged) = cmd.strip_prefix("seek_tagged:") {
            let mut parts = tagged.splitn(3, ':');
            if let (Some(ms), Some(id), Some(track)) = (parts.next(), parts.next(), parts.next()) {
                if track == self.status.track_id && valid_seek_id(id) {
                    if let Ok(position) = ms.parse() {
                        self.seek_to(position, id);
                    }
                }
            }
        } else if let Some(ms_str) = cmd.strip_prefix("seek:") {
            if let Ok(ms) = ms_str.trim().parse::<i64>() {
                self.seek_to(ms, "");
            }
        } else if cmd == "next" {
            if self.last_skip_at.map(|t| t.elapsed() < Duration::from_millis(250)).unwrap_or(false) {
                return;
            }
            self.last_skip_at = Some(std::time::Instant::now());
            self.next_track(true);
        } else if cmd == "prev" {
            if self.last_skip_at.map(|t| t.elapsed() < Duration::from_millis(250)).unwrap_or(false) {
                return;
            }
            self.last_skip_at = Some(std::time::Instant::now());
            self.prev_track();
        } else if cmd == "like" {
            if let (Some(auth), Some(cur)) = (load_auth(), self.queue.get_mut(self.index)) {
                let want_like = !self.status.liked;
                let tid = cur.id.clone();
                cur.liked = want_like;
                self.status.liked = want_like;
                write_status(&mut self.status);
                thread::spawn(move || {
                    if want_like {
                        let _ = api_like_track(&auth, &tid, false);
                    } else {
                        let _ = api_unlike_track(&auth, &tid);
                    }
                });
            }
        } else if cmd == "dislike" {
            if let (Some(auth), Some(cur)) = (load_auth(), self.queue.get(self.index).cloned()) {
                thread::spawn(move || {
                    let _ = api_like_track(&auth, &cur.id, true);
                });
            }
            self.next_track(true);
        } else if cmd == "repeat" {
            self.repeat_one = !self.repeat_one;
            self.status.repeat = self.repeat_one;
            write_status(&mut self.status);
        } else if cmd.starts_with("ynison_sync:") || cmd.starts_with("ynison_sync_radio|") {
            if self.mode == "radio" {
                return;
            }
            crate::ynison::clear_local_playback();
            let (is_radio, radio_station, want_play, rel_idx, ids_csv) =
                if let Some(rest) = cmd.strip_prefix("ynison_sync_radio|") {
                    let mut parts = rest.splitn(4, '|');
                    let wp = parts.next().unwrap_or("play") != "pause";
                    let st_raw = parts.next().unwrap_or("user:onyourwave").trim();
                    let st = if st_raw.is_empty() { "user:onyourwave" } else { st_raw };
                    let ri = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                    let csv = parts.next().unwrap_or("").trim();
                    (true, st.to_string(), wp, ri, csv)
                } else {
                    let rest = cmd.strip_prefix("ynison_sync:").unwrap_or("");
                    let mut parts = rest.splitn(3, ':');
                    let wp = parts.next().unwrap_or("play") != "pause";
                    let ri = parts.next().and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
                    let csv = parts.next().unwrap_or("").trim();
                    (false, "user:onyourwave".to_string(), wp, ri, csv)
                };
            if ids_csv.is_empty() {
                return;
            }
            let target_ids: Vec<&str> = ids_csv.split(',').filter(|s| !s.is_empty()).collect();
            if target_ids.is_empty() {
                return;
            }
            let synced_mode: String = if is_radio {
                if radio_station == "user:onyourwave" { "wave".into() } else { "station".into() }
            } else if self.mode == "wave" || self.mode == "station" {
                self.mode.clone()
            } else {
                "ynison".into()
            };
            self.ynison_managed = true;
            // Fast path 0: remote sync points to the EXACT track we are already playing/loading ->
            // never kill/restart the active pipeline (avoids 5s->0s progress bounce on YM RADIO sync)!
            let target_tid = target_ids
                .get(rel_idx.min(target_ids.len().saturating_sub(1)))
                .copied()
                .unwrap_or("");
            let already_on_track = !target_tid.is_empty()
                && self.status.track_id == target_tid
                && self.pipeline.is_some();
            if already_on_track {
                self.mode = synced_mode.clone();
                self.status.mode = synced_mode;
                if is_radio {
                    self.active_station = radio_station;
                }
                if want_play && self.status.state == "paused" {
                    self.handle_command("play");
                } else if !want_play && self.status.state == "playing" {
                    self.handle_command("pause");
                }
                return;
            }
            // Fast path 1: same queue already loaded -> jump immediately without network fetch!
            let same_queue = self.queue.len() == target_ids.len()
                && self.queue.iter().zip(target_ids.iter()).all(|(t, id)| t.id == *id);
            if same_queue {
                let idx = rel_idx.min(self.queue.len().saturating_sub(1));
                self.mode = synced_mode.clone();
                self.status.mode = synced_mode;
                if is_radio {
                    self.active_station = radio_station;
                }
                if self.index != idx || self.pipeline.is_none() {
                    self.index = idx;
                    if want_play {
                        self.start_current_track();
                    } else {
                        self.preview_current_track();
                    }
                } else if want_play {
                    self.handle_command("play");
                } else {
                    self.handle_command("pause");
                }
                self.maybe_refill_wave(false, false);
                return;
            }
            let Some(auth) = load_auth() else {
                return;
            };
            let gen = self.bump_gen();
            self.pending_play_at = None;
            if let Some(p) = self.pipeline.take() {
                p.stop();
            }
            let mode_live = if is_radio {
                if radio_station == "user:onyourwave" { "wave" } else { "station" }
            } else {
                "ynison"
            };
            self.mode = mode_live.into();
            self.status.mode = mode_live.into();
            if is_radio {
                self.active_station = radio_station.clone();
            }
            self.status.state = if want_play { "loading".into() } else { "paused".into() };
            self.status.started_ts = 0;
            self.status.error = None;
            write_status(&mut self.status);
            let csv_owned = ids_csv.to_string();
            let tx = self.tx.clone();
            let mode_tag = match (mode_live, want_play) {
                ("wave", false) => "wave_paused".to_string(),
                ("station", false) => "station_paused".to_string(),
                ("ynison", false) => "ynison_paused".to_string(),
                (m, true) => m.to_string(),
                _ => "ynison".to_string(),
            };
            thread::spawn(move || {
                let form = format!("track-ids={}", url_encode(&csv_owned));
                let res = api_post_form_json(&auth.token, "/tracks", &form).and_then(|det| {
                    let tracks: Vec<TrackInfo> = det
                        .get("result")
                        .and_then(|v| v.as_arr())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|t| parse_track_json(t, false))
                                .collect::<Vec<TrackInfo>>()
                        })
                        .unwrap_or_default();
                    if tracks.is_empty() {
                        Err("No playable tracks in Ynison queue".into())
                    } else {
                        Ok(tracks)
                    }
                });
                let _ = tx.send(DaemonEvent::ModeLoaded {
                    gen,
                    mode: mode_tag,
                    station: radio_station,
                    batch_id: String::new(),
                    start_index: rel_idx,
                    res,
                });
            });
        } else if cmd == "stop" {
            self.stop_playback();
        } else if cmd == "shutdown" {
            self.stop_playback();
            STOP_REQUESTED.store(true, Ordering::SeqCst);
        }
    }
}

fn run_daemon() -> i32 {
    let _ = fs::create_dir_all("/var/run/atrios");
    let _lock_file = match fs::OpenOptions::new()
        .create(true)
        .write(true)
        .open("/var/run/atrios/ymusic.lock")
    {
        Ok(f) => {
            use std::os::unix::io::AsRawFd;
            if unsafe { crate::sys::flock(f.as_raw_fd(), crate::sys::LOCK_EX | crate::sys::LOCK_NB) } != 0 {
                eprintln!("[ymusic] daemon already running, exiting duplicate");
                return 0;
            }
            f
        }
        Err(e) => {
            eprintln!("[ymusic] lock open failed: {e}");
            return 1;
        }
    };
    unsafe {
        signal(SIGTERM, on_stop as *const () as usize);
        signal(SIGINT, on_stop as *const () as usize);
    }
    if let Some(p) = Path::new(YMUSIC_CMD_SOCK).parent() {
        let _ = fs::create_dir_all(p);
    }
    let _ = fs::remove_file(YMUSIC_CMD_SOCK);
    let sock = match UnixDatagram::bind(YMUSIC_CMD_SOCK) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[ymusic] bind {YMUSIC_CMD_SOCK} failed: {e}");
            return 1;
        }
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(25)));

    let (tx, rx) = mpsc::channel::<DaemonEvent>();
    let mut player = PlayerState::new(tx);
    write_status(&mut player.status);
    player.warm_my_wave_in_bg();
    crate::ynison::spawn_ynison_thread(&STOP_REQUESTED);
    let mut buf = [0u8; 4096];

    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        if let Ok(n) = sock.recv(&mut buf) {
            if n > 0 {
                let line = String::from_utf8_lossy(&buf[..n]).to_string();
                player.handle_command(&line);
            }
        }
        while let Ok(ev) = rx.try_recv() {
            player.handle_event(ev);
        }
        if let Some(due) = player.pending_play_at {
            if std::time::Instant::now() >= due {
                player.pending_play_at = None;
                player.start_current_track();
            }
        }
        if player.status.state == "loading"
            && player.pipeline.as_ref().is_some_and(|p| p.has_audio() && !p.paused)
        {
            player.status.state = "playing".into();
            player.status.started_ts = now_unix_ms();
            write_status(&mut player.status);
        }
        // Smooth fade-out during the last ~2.8s of a track (only on natural playback, not radio/repeat-one)
        if player.status.state == "playing"
            && player.mode != "radio"
            && !player.repeat_one
            && player.status.duration_ms > 15_000
        {
            let cur_pos = position_at(&player.status, now_unix_ms());
            let rem = player.status.duration_ms.saturating_sub(cur_pos);
            let cur_key = player.status.seq.max(1);
            if rem > 0 && rem <= 2_800 && FADE_OUT_FOR_SEQ.load(Ordering::SeqCst) != cur_key {
                FADE_OUT_FOR_SEQ.store(cur_key, Ordering::SeqCst);
                send_mp3dec_ctrl("FADE_OUT 2600");
            }
        }
        let finished = player.pipeline.as_mut().is_some_and(ActivePipeline::is_finished);
        if finished {
            if player.pipeline.as_ref().is_some_and(|p| !p.has_audio()) {
                if let Some(pipe) = player.pipeline.take() {
                    pipe.stop();
                }
                player.report_seek_error("Audio stream ended before producing PCM".into());
            } else if player.repeat_one {
                player.start_current_track();
            } else {
                player.next_track(false);
            }
        }
    }
    player.stop_playback();
    let _ = fs::remove_file(YMUSIC_CMD_SOCK);
    0
}

fn send_cmd_only(cmd: &str) -> Result<(), String> {
    if !Path::new(YMUSIC_CMD_SOCK).exists() {
        return Err("Yandex Music daemon not running".into());
    }
    let sock = UnixDatagram::unbound().map_err(|e| e.to_string())?;
    sock.send_to(cmd.as_bytes(), YMUSIC_CMD_SOCK)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn ensure_daemon_if_logged_in() {
    if load_auth().is_none() || !crate::ynison::is_ynison_enabled() {
        return;
    }
    if send_cmd_only("ping").is_ok() {
        return;
    }
    let bin = if Path::new("/usr/lib/atrios/atrios-runtime").exists() {
        "/usr/lib/atrios/atrios-runtime"
    } else {
        "/usr/lib/atrios/ymusic"
    };
    let _ = Command::new(bin)
        .args(["ymusic", "daemon"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn send_or_spawn_command(cmd: &str) -> Result<(), String> {
    if send_cmd_only(cmd).is_ok() {
        return Ok(());
    }
    let bin = if Path::new("/usr/lib/atrios/atrios-runtime").exists() {
        "/usr/lib/atrios/atrios-runtime"
    } else {
        "/usr/lib/atrios/ota"
    };
    Command::new(bin)
        .args(["ymusic", "daemon"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed starting ymusic daemon: {e}"))?;
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(50));
        if send_cmd_only(cmd).is_ok() {
            return Ok(());
        }
    }
    Err("Timed out waiting for ymusic daemon".into())
}

pub fn trigger_play(mode: &str, query: Option<&str>) -> Result<YMusicStatus, String> {
    if mode == "radio" {
        let url = query.unwrap_or("").trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("Invalid radio stream URL".into());
        }
        let wire = format!("play:radio:{url}");
        let mut st = read_status();
        st.mode = "radio".into();
        st.state = "loading".into();
        st.error = None;
        write_status(&mut st);
        send_or_spawn_command(&wire)?;
        return Ok(st);
    }
    if load_auth().is_none() {
        return Err("Not logged in to Yandex Music — sign in via AtriOS Android app".into());
    }
    let wire = match mode {
        "wave" => "play:wave".to_string(),
        "likes" => "play:likes".to_string(),
        "chart" => "play:chart".to_string(),
        "station" => format!("play:station:{}", query.unwrap_or("user:onyourwave").trim()),
        "playlist" => format!("play:playlist:{}", query.unwrap_or("").trim()),
        "track" => {
            let tid = query.unwrap_or("").trim();
            if tid.is_empty() {
                return Err("Missing track_id".into());
            }
            format!("play:track:{tid}")
        }
        "album" => {
            let aid = query.unwrap_or("").trim();
            if aid.is_empty() {
                return Err("Missing album_id".into());
            }
            format!("play:album:{aid}")
        }
        "search" => {
            let q = query.unwrap_or("").trim();
            if q.is_empty() {
                return Err("Missing search query".into());
            }
            format!("play:search:{q}")
        }
        _ => return Err(format!("Unsupported play mode: {mode}")),
    };
    let mut st = read_status();
    st.mode = mode.into();
    st.state = "loading".into();
    st.error = None;
    write_status(&mut st);
    send_or_spawn_command(&wire)?;
    Ok(st)
}

fn valid_seek_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn trigger_seek(position_ms: i64, id: &str, track: &str) -> Result<YMusicStatus, String> {
    let target = position_ms.max(0);
    let before = read_status();
    if before.track_id.is_empty() || before.duration_ms <= 0
        || !matches!(before.state.as_str(), "playing" | "paused" | "loading")
    {
        return Err("Нет трека для перемотки".into());
    }
    let command = if id.is_empty() {
        format!("seek:{target}")
    } else {
        if !valid_seek_id(id) || track.len() > 128 || track.chars().any(char::is_control) {
            return Err("Неверный запрос перемотки".into());
        }
        if track != before.track_id {
            return Err("Трек сменился до перемотки".into());
        }
        format!("seek_tagged:{target}:{id}:{track}")
    };
    send_or_spawn_command(&command)?;
    for _ in 0..10 {
        thread::sleep(Duration::from_millis(10));
        let cur = read_status();
        let acknowledged = if id.is_empty() { cur.seq > before.seq } else { cur.seek_id == id };
        if acknowledged {
            return Ok(cur);
        }
    }
    Ok(read_status())
}

pub fn trigger_control(action: &str) -> Result<YMusicStatus, String> {
    if !matches!(action, "play" | "pause" | "toggle" | "next" | "prev" | "like" | "dislike" | "repeat" | "stop") {
        return Err(format!("Unsupported ymusic action: {action}"));
    }
    if action == "stop" {
        let _ = send_cmd_only("stop");
        let mut st = read_status();
        st.state = "idle".into();
        write_status(&mut st);
        return Ok(st);
    }
    let before = read_status();
    send_or_spawn_command(action)?;
    // Wait up to 90ms for daemon to apply the command and bump seq so reply never carries stale pre-command state!
    for _ in 0..9 {
        thread::sleep(Duration::from_millis(10));
        let cur = read_status();
        if cur.seq > before.seq || cur.updated_ms > before.updated_ms {
            return Ok(cur);
        }
    }
    Ok(read_status())
}

pub fn run(args: &[String]) -> i32 {
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("status");
    match cmd {
        "daemon" => run_daemon(),
        "status" => {
            println!("{}", read_status_json().to_string_pretty());
            0
        }
        "login" if args.len() >= 2 => match login_with_token(&args[1]) {
            Ok(st) => {
                println!("{}", st.to_json().to_string_pretty());
                0
            }
            Err(e) => {
                eprintln!("[ymusic] login error: {e}");
                1
            }
        },
        "logout" => {
            println!("{}", logout().to_json().to_string_pretty());
            0
        }
        "station" if args.len() >= 2 => {
            let st_seed = args[1..].join(" ");
            match trigger_play("station", Some(&st_seed)) {
                Ok(st) => {
                    println!("{}", st.to_json().to_string_pretty());
                    0
                }
                Err(e) => {
                    eprintln!("[ymusic] {e}");
                    1
                }
            }
        }
        "radio-search" if args.len() >= 2 => {
            let q = args[1..].join(" ");
            match search_radio_browser(&q) {
                Ok((name, url)) => {
                    let j = obj(vec![
                        ("ok", Json::Bool(true)),
                        ("name", Json::Str(name)),
                        ("url", Json::Str(url)),
                    ]);
                    println!("{}", j.to_string_pretty());
                    0
                }
                Err(e) => {
                    let j = obj(vec![
                        ("ok", Json::Bool(false)),
                        ("error", Json::Str(e)),
                    ]);
                    println!("{}", j.to_string_pretty());
                    1
                }
            }
        }
        "radio" => {
            let url = args.get(1).map(|s| s.as_str()).unwrap_or("");
            match trigger_play("radio", Some(url)) {
                Ok(st) => {
                    println!("{}", st.to_json().to_string_pretty());
                    0
                }
                Err(e) => {
                    eprintln!("[ymusic] {e}");
                    1
                }
            }
        }
        "wave" => match trigger_play("wave", None) {
            Ok(st) => {
                println!("{}", st.to_json().to_string_pretty());
                0
            }
            Err(e) => {
                eprintln!("[ymusic] {e}");
                1
            }
        },
        "likes" => match trigger_play("likes", None) {
            Ok(st) => {
                println!("{}", st.to_json().to_string_pretty());
                0
            }
            Err(e) => {
                eprintln!("[ymusic] {e}");
                1
            }
        },
        "search" if args.len() >= 2 => {
            let q = args[1..].join(" ");
            match trigger_play("search", Some(&q)) {
                Ok(st) => {
                    println!("{}", st.to_json().to_string_pretty());
                    0
                }
                Err(e) => {
                    eprintln!("[ymusic] {e}");
                    1
                }
            }
        }
        "search-json" if args.len() >= 2 => {
            let q = args[1..].join(" ");
            match load_auth() {
                Some(auth) => match fetch_search(&auth, &q) {
                    Ok(tracks) => {
                        if let Some(first) = tracks.first() {
                            let j = obj(vec![
                                ("ok", Json::Bool(true)),
                                ("id", Json::Str(first.id.clone())),
                                ("title", Json::Str(first.title.clone())),
                                ("artist", Json::Str(first.artist.clone())),
                            ]);
                            println!("{}", j.to_string_pretty());
                            0
                        } else {
                            println!(r#"{{"ok":false,"error":"empty"}}"#);
                            1
                        }
                    }
                    Err(e) => {
                        let j = obj(vec![
                            ("ok", Json::Bool(false)),
                            ("error", Json::Str(e)),
                        ]);
                        println!("{}", j.to_string_pretty());
                        1
                    }
                },
                None => {
                    println!(r#"{{"ok":false,"error":"not_logged_in"}}"#);
                    1
                }
            }
        }
        "play" | "pause" | "toggle" | "next" | "prev" | "like" | "dislike" | "repeat" | "stop" => {
            match trigger_control(cmd) {
                Ok(st) => {
                    println!("{}", st.to_json().to_string_pretty());
                    0
                }
                Err(e) => {
                    eprintln!("[ymusic] {e}");
                    1
                }
            }
        }
        "now" => {
            announce_now_playing();
            0
        }
        _ => {
            println!("Usage: atrios-runtime ymusic [status|login <token>|logout|radio <url>|wave|station <seed>|likes|search <query>|play|pause|next|prev|like|dislike|repeat|stop|now|daemon]");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_pipeline::{first_mp3_frame, mp3_frame};

    #[test]
    fn md5_known_vectors_and_ymusic_stream_sign() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex(b"message digest"),
            "f96b697d7cb7938d525a2f31aaf161d0"
        );
        // Verify Yandex Music sign strips leading '/' and prepends salt
        let s1 = ymusic_stream_sign("/get-mp3/abc/123", "secret");
        let s2 = ymusic_stream_sign("get-mp3/abc/123", "secret");
        assert_eq!(s1, s2);
        assert_eq!(s1, md5_hex(b"XGRlBW9FXlekgbPrRHuSiAget-mp3/abc/123secret"));

        let url = build_stream_url("s123.storage.yandex.net", "mp3", "/rmusic/U2FsdGVk/track.mp3", "0005f", "salt123");
        assert!(url.starts_with("https://s123.storage.yandex.net/get-mp3/"));
        assert!(url.ends_with("/0005f/rmusic/U2FsdGVk/track.mp3"));
    }

    #[test]
    fn mp3_seek_uses_sample_time_in_a_variable_bitrate_stream() {
        let mut mp3 = b"ID3\x04\x00\x00\x00\x00\x00\x04tag!".to_vec();
        let mut offsets = Vec::new();
        for i in 0..60 {
            offsets.push(mp3.len());
            let hdr = [0xff, 0xfb, if i < 30 { 0x50 } else { 0xe0 }, 0];
            let frame = mp3_frame(&hdr).unwrap();
            mp3.extend(hdr);
            mp3.resize(mp3.len() + frame.len - 4, 0);
        }
        assert_eq!(first_mp3_frame(&mp3).unwrap().0, 14);
        let point = mp3_seek_point(&mp3, 1000).unwrap();
        assert_eq!(point.byte_offset, offsets[26]);
        assert_eq!(point.skip_samples, 44_100 - 26 * 1152);
        assert_eq!(point.position_ms, 1000);
        assert_eq!(mp3_seek_point(&mp3, 0).unwrap().skip_samples, 0);
        assert!(mp3_seek_point(b"not audio", 1000).is_none());
    }

    #[test]
    fn music_quality_changes_stream_priority_and_cache_namespace() {
        assert!(MusicQuality::parse("lossless").is_none());
        assert!(MusicQuality::Economy.mp3_rating(128) > MusicQuality::Economy.mp3_rating(320));
        assert!(MusicQuality::Balanced.mp3_rating(192) > MusicQuality::Balanced.mp3_rating(320));
        assert!(MusicQuality::High.mp3_rating(320) > MusicQuality::High.mp3_rating(128));
        assert_ne!(MusicQuality::Balanced.cache_key("10"), MusicQuality::High.cache_key("10"));
    }

    #[test]
    fn download_info_xml_and_json_parsing() {
        let xml = b"<download-info><host>s1.yandex.net</host><path>/rmusic/a.mp3</path><ts>12345</ts><s>abcde</s></download-info>";
        assert_eq!(
            parse_download_info_payload(xml).unwrap(),
            ("s1.yandex.net".into(), "/rmusic/a.mp3".into(), "12345".into(), "abcde".into())
        );
        let js = br#"{"host":"s2.yandex.net","path":"/rmusic/b.mp3","ts":"67890","s":"xyz"}"#;
        assert_eq!(
            parse_download_info_payload(js).unwrap(),
            ("s2.yandex.net".into(), "/rmusic/b.mp3".into(), "67890".into(), "xyz".into())
        );
    }



    #[test]
    fn radio_browser_json_prefers_mp3_over_ogg() {
        let sample = br#"[
            {"name":"Ogg Radio","url":"http://a.test/s.ogg","codec":"OGG"},
            {"name":"Hit Test","url":"http://fallback.test/old","url_resolved":"https://cdn.test/hit.mp3","codec":"MP3"}
        ]"#;
        let got = parse_radio_browser_json(sample).unwrap();
        assert_eq!(got.0, "Hit Test");
        assert_eq!(got.1, "https://cdn.test/hit.mp3");
    }

    #[test]
    fn ymusic_status_json_contract_fields() {
        let st = YMusicStatus::default_idle();
        let j = st.to_json();
        for key in [
            "logged_in",
            "login",
            "display_name",
            "uid",
            "state",
            "mode",
            "track_id",
            "title",
            "artist",
            "album",
            "duration_ms",
            "liked",
            "error",
            "updated_ts",
        ] {
            assert!(j.get(key).is_some(), "missing contracted key: {key}");
        }
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    fn mk(id: &str, artist: &str, title: &str) -> TrackInfo {
        TrackInfo {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            album_id: String::new(),
            cover_url: String::new(),
            duration_ms: 210_000,
            liked: false,
        }
    }

    #[test]
    fn search_query_cleanup_and_ranking_prefer_original() {
        assert_eq!(clean_search_query("Атри, включи песню Группа крови пожалуйста"), "Группа крови");
        assert_eq!(strip_ru_case_endings("Дмитрия Маликова"), "дмитрий маликов");
        let ranked = rank_search_tracks(
            "Кино Группа крови",
            vec![
                mk("1", "Karaoke Stars", "Группа крови (Караоке)"),
                mk("2", "DJ Sped", "Группа крови (Sped Up)"),
                mk("3", "Кино", "Группа крови"),
                mk("4", "Кино", "Группа крови"),
            ],
        );
        assert_eq!(ranked[0].id, "3");
        assert_eq!(ranked.len(), 3); // deduped duplicate artist+title
    }
}
