//! Music services & authentication ported from AtriOS:
//! - `YandexDeviceAuth`: QR / Device Code OAuth flow (`https://ya.ru/device`)
//!   (much better UX than copy-pasting raw OAuth tokens)
//! - `InternetRadio`: 24 live-verified Russian & world stations + Russian fuzzy matching
//! - `SoundCloud`: public API endpoint builders (no login required for search/trends)

use serde_json::Value;

// ---------------------------------------------------------------------------
// 1. Yandex Music Device Code / QR OAuth flow (ya.ru/device)
// ---------------------------------------------------------------------------

pub const YM_OAUTH_DEVICE_CODE_URL: &str = "https://oauth.yandex.ru/device/code";
pub const YM_OAUTH_TOKEN_URL: &str = "https://oauth.yandex.ru/token";
pub const YM_OAUTH_DEVICE_CLIENT_ID: &str = "23cabbbdc6cd418abb4b39c32c41195d";
pub const YM_OAUTH_DEVICE_CLIENT_SECRET: &str = "53bc75238f0c4d08a118e51fe9203300";
pub const YM_OAUTH_DEVICE_SCOPE: &str = "music:content music:read music:write";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCodeSession {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub interval_secs: u64,
    pub expires_in_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevicePollResult {
    Pending,
    SlowDown,
    Expired(String),
    Authorized(String),
    Error(String),
}

pub fn build_device_code_request_body(client_id: &str, scope: &str) -> String {
    let id = url_encode(client_id);
    let sc = url_encode(scope);
    format!("client_id={id}&scope={sc}")
}

pub fn build_device_token_request_body(
    device_code: &str,
    client_id: &str,
    client_secret: &str,
) -> String {
    format!(
        "grant_type=device_code&code={}&client_id={}&client_secret={}",
        url_encode(device_code),
        url_encode(client_id),
        url_encode(client_secret),
    )
}

pub fn parse_device_code_json(raw: &str) -> Option<DeviceCodeSession> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let device_code = v.get("device_code")?.as_str()?.trim().to_string();
    let user_code = v.get("user_code")?.as_str()?.trim().to_string();
    if device_code.is_empty() || user_code.is_empty() {
        return None;
    }
    let verification_url = v
        .get("verification_url")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("https://ya.ru/device")
        .to_string();
    let interval_secs = v.get("interval").and_then(Value::as_u64).unwrap_or(5).max(1);
    let expires_in_secs = v.get("expires_in").and_then(Value::as_u64).unwrap_or(300);
    Some(DeviceCodeSession {
        device_code,
        user_code,
        verification_url,
        interval_secs,
        expires_in_secs,
    })
}

pub fn classify_device_token_response(http_status: u16, raw: &str) -> DevicePollResult {
    let v: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
    if (200..=299).contains(&http_status) {
        if let Some(tok) = v
            .get("access_token")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            return DevicePollResult::Authorized(tok.trim().to_string());
        }
    }
    match v.get("error").and_then(Value::as_str).unwrap_or("") {
        "authorization_pending" => DevicePollResult::Pending,
        "slow_down" => DevicePollResult::SlowDown,
        "expired_token" => DevicePollResult::Expired(
            v.get("error_description")
                .and_then(Value::as_str)
                .unwrap_or("Код истёк")
                .to_string(),
        ),
        other if !other.is_empty() => DevicePollResult::Error(other.to_string()),
        _ => DevicePollResult::Error(format!("HTTP {http_status}")),
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 2. Internet Radio preset catalog (24 verified stations from AtriOS)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct RadioPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub genre: &'static str,
    pub url: &'static str,
    pub codec: &'static str,
    pub bitrate: u16,
    pub aliases: &'static str,
}

pub const BUILTIN_RADIO_PRESETS: &[RadioPreset] = &[
    RadioPreset { id: "ru_europa_plus", name: "Европа Плюс", genre: "Поп", url: "http://ep256.hostingradio.ru:8052/europaplus256.mp3", codec: "MP3", bitrate: 256, aliases: "europa plus европа плюс еу pop" },
    RadioPreset { id: "ru_rusradio", name: "Русское Радио", genre: "Поп", url: "https://rusradio.hostingradio.ru/rusradio128.mp3", codec: "MP3", bitrate: 128, aliases: "russkoe radio русское радио поп" },
    RadioPreset { id: "ru_hit_fm", name: "Хит FM", genre: "Поп", url: "https://hitfm.hostingradio.ru/hitfm128.mp3", codec: "MP3", bitrate: 128, aliases: "hit fm хит фм" },
    RadioPreset { id: "ru_marusya", name: "Маруся ФМ", genre: "Поп", url: "https://listen.vdfm.ru:8000/marusya", codec: "MP3", bitrate: 128, aliases: "marusya fm маруся фм" },
    RadioPreset { id: "ru_vanya", name: "Радио Ваня", genre: "Поп", url: "https://icecast-radiovanya.cdnvideo.ru/radiovanya", codec: "AAC+", bitrate: 64, aliases: "radio vanya радио ваня" },
    RadioPreset { id: "ru_record", name: "Radio Record", genre: "Электроника", url: "https://radiorecord.hostingradio.ru/rr_main96.aacp", codec: "AAC", bitrate: 96, aliases: "radio record рекорд радио рекорд электроника dance" },
    RadioPreset { id: "ru_dfm_dance", name: "DFM Russian Dance", genre: "Электроника", url: "https://dfm-dfmrusdance.hostingradio.ru/dfmrusdance96.aacp", codec: "AAC+", bitrate: 96, aliases: "dfm дфм танцевальная электроника клубная" },
    RadioPreset { id: "ru_dfm_90", name: "DFM Дискач 90-х", genre: "Ретро", url: "https://dfm-disc90.hostingradio.ru/disc9096.aacp", codec: "AAC+", bitrate: 96, aliases: "dfm дискотека 90 дискач девяностые" },
    RadioPreset { id: "ru_mixadance", name: "Mixadance FM", genre: "Электроника", url: "https://stream.mixadance.fm/mixadance", codec: "MP3", bitrate: 192, aliases: "mixadance миксаденс house club" },
    RadioPreset { id: "ru_nashe", name: "Наше Радио", genre: "Рок", url: "http://nashe1.hostingradio.ru/nashe-128.mp3", codec: "MP3", bitrate: 128, aliases: "nashe radio наше радио русский рок rock" },
    RadioPreset { id: "ru_rus_rock", name: "Русский Рок", genre: "Рок", url: "http://rock.volna.top/RusRock", codec: "MP3", bitrate: 128, aliases: "russian rock русский рок альтернатива" },
    RadioPreset { id: "ru_monte_carlo", name: "Радио Монте-Карло", genre: "Чилл", url: "https://mc-mcgold.hostingradio.ru/mcgold96.aacp", codec: "AAC+", bitrate: 96, aliases: "monte carlo монте карло lounge лаунж" },
    RadioPreset { id: "ru_relax_chill", name: "Relax FM Chillout", genre: "Чилл", url: "https://pub0101.101.ru/stream/trust/mp3/128/24", codec: "MP3", bitrate: 128, aliases: "relax fm chillout релакс фм чиллаут спокойная" },
    RadioPreset { id: "ru_relax_jazz", name: "Relax FM Smooth Jazz", genre: "Джаз", url: "https://pub0201.101.ru/stream/trust/mp3/128/31", codec: "MP3", bitrate: 128, aliases: "relax jazz релакс джаз smooth" },
    RadioPreset { id: "ru_retro_fm", name: "Ретро ФМ", genre: "Ретро", url: "http://retroserver.streamr.ru:8043/retro128", codec: "MP3", bitrate: 128, aliases: "retro fm ретро фм хиты 80 90" },
    RadioPreset { id: "ru_radio7", name: "Радио 7 на семи холмах", genre: "Ретро", url: "http://radio7server.streamr.ru:8040/radio7256.mp3", codec: "MP3", bitrate: 256, aliases: "radio 7 радио 7 на семи холмах" },
    RadioPreset { id: "ru_chanson", name: "Шансон Радио", genre: "Шансон", url: "http://chanson.hostingradio.ru:8041/chanson128.mp3", codec: "MP3", bitrate: 128, aliases: "chanson шансон" },
    RadioPreset { id: "ru_dorognoe", name: "Дорожное радио", genre: "Шансон", url: "http://dorognoe.hostingradio.ru:8000/dorognoe", codec: "MP3", bitrate: 128, aliases: "dorognoe дорожное радио в дорогу" },
    RadioPreset { id: "ru_mayak", name: "Радио Маяк", genre: "Новости", url: "http://icecast.vgtrk.cdnvideo.ru/mayakfm_mp3_192kbps", codec: "MP3", bitrate: 192, aliases: "mayak радио маяк разговорное" },
    RadioPreset { id: "ru_vesti_fm", name: "Вести FM", genre: "Новости", url: "https://icecast-vgtrk.cdnvideo.ru/vestifm_mp3_192kbps", codec: "MP3", bitrate: 192, aliases: "vesti fm вести фм новости" },
    RadioPreset { id: "ru_humor_fm", name: "Юмор FM", genre: "Новости", url: "http://pub0101.101.ru:8000/stream/air/aac/64/102", codec: "AAC", bitrate: 64, aliases: "humor юмор фм комедия 102 fm 102 фм сто два" },
    RadioPreset { id: "world_lofi", name: "Lofi 24/7", genre: "Чилл", url: "http://usa9.fastcast4u.com/proxy/jamz?mp=/1", codec: "MP3", bitrate: 128, aliases: "lofi lo-fi лоуфай учеба сон фоновая" },
    RadioPreset { id: "world_paradise", name: "Radio Paradise", genre: "Рок", url: "http://stream-uk1.radioparadise.com/mp3-192", codec: "MP3", bitrate: 192, aliases: "radio paradise инди альтернатива" },
    RadioPreset { id: "world_classic_vinyl", name: "Classic Vinyl HD", genre: "Джаз", url: "https://icecast.walmradio.com:8443/classic", codec: "MP3", bitrate: 320, aliases: "classic vinyl винил классика ретро джаз" },
    RadioPreset { id: "ru_avtoradio", name: "Авторадио", genre: "Поп", url: "http://23.105.238.4/gpm-avtoradio495.aacp", codec: "AAC+", bitrate: 96, aliases: "avtoradio авторадио авто радио" },
    RadioPreset { id: "ru_silver_rain", name: "Серебряный Дождь", genre: "Новости", url: "https://silverrain.hostingradio.ru/silver128.mp3", codec: "MP3", bitrate: 128, aliases: "silver rain серебряный дождь дождь" },
    RadioPreset { id: "ru_business_fm", name: "Бизнес FM", genre: "Новости", url: "https://bfm.hostingradio.ru:9075/fm", codec: "MP3", bitrate: 128, aliases: "business fm бизнес фм бизнес бфм bfm" },
    RadioPreset { id: "ru_maximum", name: "Радио Максимум", genre: "Рок", url: "https://maximum.hostingradio.ru/maximum96.aacp", codec: "AAC+", bitrate: 96, aliases: "maximum максимум радио максимум" },
    RadioPreset { id: "ru_jazz", name: "Радио Джаз", genre: "Джаз", url: "https://nashe1.hostingradio.ru/jazz-256", codec: "MP3", bitrate: 256, aliases: "jazz джаз радио джаз" },
];

pub fn is_valid_stream_url(url: &str) -> bool {
    let u = url.trim();
    (u.starts_with("http://") || u.starts_with("https://"))
        && u.len() > 10
        && !u.contains(char::is_whitespace)
}

fn strip_radio_fillers(query: &str) -> String {
    const FILLERS: &[&str] = &[
        "радиостанция", "радио", "волну", "волна", "radio", "fm", "фм", "эфэм", "эф", "эм",
        "онлайн", "stream", "пожалуйста", "включи", "поставь", "запусти", "играй",
    ];
    query
        .to_lowercase()
        .replace('ё', "е")
        .replace('-', " ")
        .replace("европу", "европа")
        .replace("марусю", "маруся")
        .replace("ваню", "ваня")
        .replace("макса", "максимум")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !FILLERS.contains(w))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn match_radio_preset(query: &str) -> Option<&'static RadioPreset> {
    let needle = strip_radio_fillers(query);
    if needle.is_empty() {
        return None;
    }
    BUILTIN_RADIO_PRESETS.iter().find(|p| {
        let name = p.name.to_lowercase().replace('ё', "е").replace('-', " ");
        let aliases = p.aliases.to_lowercase().replace('ё', "е").replace('-', " ");
        name.contains(&needle) || aliases.contains(&needle)
            || (!name.is_empty() && needle.contains(&name))
    })
}

/// Radio Browser API search URL for lesser-known Russian stations (ported from takt-speaker).
pub fn radio_browser_search_url(query: &str) -> String {
    format!(
        "https://de1.api.radio-browser.info/json/stations/search?countrycode=RU&hidebroken=true&order=clickcount&reverse=true&limit=3&name={}",
        url_encode(query.trim())
    )
}

// ---------------------------------------------------------------------------
// 3. SoundCloud public API helpers (search & trends with no login)
// ---------------------------------------------------------------------------

pub const SOUNDCLOUD_API_BASE: &str = "https://api-v2.soundcloud.com";

pub fn soundcloud_search_url(query: &str, client_id: &str, limit: usize) -> String {
    format!(
        "{SOUNDCLOUD_API_BASE}/search/tracks?q={}&client_id={}&limit={}",
        url_encode(query.trim()),
        url_encode(client_id.trim()),
        limit.clamp(1, 50),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yandex_device_code_parse_and_poll_classification() {
        let raw = r#"{"device_code":"dev123","user_code":"ABCD-1234","verification_url":"https://ya.ru/device","interval":5,"expires_in":300}"#;
        let s = parse_device_code_json(raw).unwrap();
        assert_eq!(s.user_code, "ABCD-1234");
        assert_eq!(s.verification_url, "https://ya.ru/device");
        assert_eq!(
            classify_device_token_response(400, r#"{"error":"authorization_pending"}"#),
            DevicePollResult::Pending
        );
        assert_eq!(
            classify_device_token_response(200, r#"{"access_token":"y0_abc"}"#),
            DevicePollResult::Authorized("y0_abc".into())
        );
    }

    #[test]
    fn radio_preset_matching_strips_fillers() {
        assert_eq!(BUILTIN_RADIO_PRESETS.len(), 29);
        assert_eq!(match_radio_preset("радио Европа Плюс").unwrap().id, "ru_europa_plus");
        assert_eq!(match_radio_preset("рекорд фм").unwrap().id, "ru_record");
        assert!(is_valid_stream_url("https://radiorecord.hostingradio.ru/rr_main96.aacp"));
        assert!(!is_valid_stream_url("file:///etc/passwd"));
    }

    #[test]
    fn soundcloud_search_url_encodes_query() {
        let u = soundcloud_search_url("кино группа крови", "cid", 10);
        assert!(u.starts_with("https://api-v2.soundcloud.com/search/tracks?q="));
        assert!(u.contains("&client_id=cid&limit=10"));
    }
}


/// Unified playback snapshot schema shared by Yandex Music, Spotify Connect,
/// SoundCloud, and Internet Radio so the Android player stays in sync across providers.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UnifiedPlaybackState {
    pub provider: String, // "yandex" | "spotify" | "soundcloud" | "radio"
    pub state: String,    // "idle" | "loading" | "playing" | "paused"
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: String,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub liked: bool,
    pub repeat: bool,
    pub can_prev: bool,
    pub can_next: bool,
    pub updated_ms: u64,
}

impl UnifiedPlaybackState {
    pub fn normalized_provider(provider: &str) -> &'static str {
        match provider.trim().to_ascii_lowercase().as_str() {
            "spotify" | "librespot" => "spotify",
            "soundcloud" | "sc" => "soundcloud",
            "radio" | "internet_radio" => "radio",
            _ => "yandex",
        }
    }

    pub fn from_external(
        provider: &str,
        playing: bool,
        track_id: impl Into<String>,
        title: impl Into<String>,
        artist: impl Into<String>,
        cover_url: impl Into<String>,
        position_ms: u64,
        duration_ms: u64,
        updated_ms: u64,
    ) -> Self {
        let p = Self::normalized_provider(provider);
        Self {
            provider: p.to_string(),
            state: if playing { "playing" } else { "paused" }.to_string(),
            track_id: track_id.into(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            cover_url: cover_url.into(),
            duration_ms,
            position_ms: position_ms.min(if duration_ms > 0 { duration_ms } else { position_ms }),
            liked: false,
            repeat: false,
            can_prev: p != "radio",
            can_next: p != "radio",
            updated_ms,
        }
    }

    pub fn to_status_json(&self) -> serde_json::Value {
        serde_json::json!({
            "provider": self.provider,
            "source": self.provider,
            "state": self.state,
            "mode": self.provider,
            "track_id": self.track_id,
            "title": self.title,
            "artist": self.artist,
            "album": self.album,
            "cover_url": self.cover_url,
            "duration_ms": self.duration_ms,
            "position_ms": self.position_ms,
            "liked": self.liked,
            "repeat": self.repeat,
            "can_prev": self.can_prev,
            "can_next": self.can_next,
            "updated_ms": self.updated_ms,
        })
    }
}

#[cfg(test)]
mod unified_player_tests {
    use super::*;

    #[test]
    fn normalizes_spotify_and_soundcloud_into_player_status() {
        let sp = UnifiedPlaybackState::from_external(
            "librespot",
            true,
            "sp:123",
            "Track A",
            "Artist A",
            "https://i.scdn.co/a.jpg",
            45_000,
            180_000,
            1_700_000_000_000,
        );
        assert_eq!(sp.provider, "spotify");
        assert_eq!(sp.state, "playing");
        assert!(sp.can_next && sp.can_prev);
        let js = sp.to_status_json();
        assert_eq!(js["provider"], "spotify");
        assert_eq!(js["position_ms"], 45_000);

        let sc = UnifiedPlaybackState::from_external(
            "sc",
            false,
            "999",
            "SC Mix",
            "DJ",
            "",
            999_999,
            120_000,
            1_700_000_000_001,
        );
        assert_eq!(sc.provider, "soundcloud");
        assert_eq!(sc.state, "paused");
        assert_eq!(sc.position_ms, 120_000);
    }
}
