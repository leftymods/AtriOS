//! OpenStation system, audio recovery, media matching, receiver spec, and minimal MQTT helpers.
//!
//! Covers:
//! - `spotify_track_match` & `soundcloud_track_match` (artwork upgrade + transcoding scoring).
//! - `media_receivers` (librespot / shairport-sync specs and status snapshot).
//! - `audio_recovery_policy` (`CaptureSignalMonitor` zero/frozen/flat chunk detection).
//! - `alsa_mixer_policy` (safe playback/capture mute & clamp).
//! - `startup_volume_policy` (clamps reboot volume to safe night/startup ceiling).
//! - `stability::RecoveryBudget` (bounded exponential backoff with 60s healthy reset).
//! - Minimal MQTT v3.1.1 packet encoder (`CONNECT`, `PUBLISH`, `SUBSCRIBE`, `PINGREQ`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------------------
// 1. Spotify & SoundCloud Track Matching
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpotifyTrackRequest {
    pub query: String,
    pub title: String,
    pub artist: String,
}

impl SpotifyTrackRequest {
    pub fn search_term(&self) -> String {
        if self.title.is_empty() && self.artist.is_empty() {
            self.query.clone()
        } else if self.title.is_empty() {
            format!("artist:{}", self.artist)
        } else if self.artist.is_empty() {
            format!("track:{}", self.title)
        } else {
            format!("track:{} artist:{}", self.title, self.artist)
        }
    }
}

pub fn catalog_name_norm(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        let lower = match ch {
            'A'..='Z' => (ch as u8 - b'A' + b'a') as char,
            '\u{0401}' => '\u{0451}',
            '\u{0410}'..='\u{042F}' => char::from_u32(ch as u32 + 0x20).unwrap_or(ch),
            _ => ch,
        };
        if lower.is_alphanumeric() {
            out.push(lower);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

pub fn spotify_track_matches(
    req: &SpotifyTrackRequest,
    title: &str,
    artists: &[&str],
) -> bool {
    let full_title = catalog_name_norm(title);
    let cut = [" (", " [", " - "]
        .iter()
        .filter_map(|sep| title.find(sep))
        .min()
        .unwrap_or(title.len());
    let base_title = catalog_name_norm(&title[..cut]);
    let req_title = catalog_name_norm(&req.title);
    let req_artist = catalog_name_norm(&req.artist);
    let term = catalog_name_norm(&req.query);
    let title_ok = |n: &str| full_title == n || base_title == n;

    if !req.title.is_empty() && (req_title.is_empty() || !title_ok(&req_title)) {
        return false;
    }
    if !req.artist.is_empty() {
        return !req_artist.is_empty()
            && artists.iter().any(|a| catalog_name_norm(a) == req_artist);
    }
    if !req_title.is_empty() {
        return true;
    }
    if term.is_empty() {
        return false;
    }
    if title_ok(&term) {
        return true;
    }
    artists.iter().any(|a| {
        let n = catalog_name_norm(a);
        !n.is_empty()
            && (term == n
                || term == format!("{full_title} {n}")
                || term == format!("{base_title} {n}"))
    })
}

pub fn soundcloud_upgrade_artwork_url(url: &str) -> String {
    if let Some(pos) = url.find("-large.") {
        let mut s = url.to_string();
        s.replace_range(pos..pos + 7, "-t500x500.");
        s
    } else {
        url.to_string()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoundCloudTranscoding {
    pub url: String,
    pub protocol: String,
    pub mime_type: String,
    pub is_snip: bool,
    pub drm_only: bool,
}

pub fn soundcloud_select_best_transcoding(track: &Value) -> SoundCloudTranscoding {
    let mut best = SoundCloudTranscoding::default();
    let Some(items) = track
        .get("media")
        .and_then(|m| m.get("transcodings"))
        .and_then(Value::as_array)
    else {
        return best;
    };
    let mut best_score = -1i32;
    let mut saw_drm = false;
    for item in items {
        let url = item.get("url").and_then(Value::as_str).unwrap_or("");
        if url.is_empty() {
            continue;
        }
        let fmt = item.get("format");
        let proto = fmt
            .and_then(|f| f.get("protocol"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let mime = fmt
            .and_then(|f| f.get("mime_type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let preset = item.get("preset").and_then(Value::as_str).unwrap_or("");
        let is_snip = item.get("snipped").and_then(Value::as_bool).unwrap_or(false);

        let mut base = if proto == "progressive" {
            300
        } else if proto == "hls" {
            if mime.contains("audio/mp4") || mime.contains("mp4a") {
                240
            } else if mime.contains("mpeg") && !mime.contains("mpegurl") {
                180
            } else {
                100
            }
        } else {
            if proto.contains("encrypted") || mime.contains("drm") {
                saw_drm = true;
            }
            continue;
        };
        if preset.contains("160k") || preset.contains("256k") {
            base += 20;
        } else if preset.contains("128k") {
            base += 15;
        }
        let score = if is_snip { base } else { 1000 + base };
        if score > best_score {
            best_score = score;
            best = SoundCloudTranscoding {
                url: url.to_string(),
                protocol: proto.to_string(),
                mime_type: mime.to_string(),
                is_snip,
                drm_only: false,
            };
        }
    }
    if best_score < 0 && saw_drm {
        best.drm_only = true;
    }
    best
}

// ---------------------------------------------------------------------------
// 2. Media Receiver Specs (`net/media_receivers.hpp`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaReceiverInfo {
    pub id: &'static str,
    pub binary: &'static str,
    pub display_name: &'static str,
    pub default_port: u16,
}

pub const MEDIA_RECEIVERS: &[MediaReceiverInfo] = &[
    MediaReceiverInfo {
        id: "spotify",
        binary: "librespot",
        display_name: "Spotify Connect",
        default_port: 0,
    },
    MediaReceiverInfo {
        id: "airplay",
        binary: "shairport-sync",
        display_name: "AirPlay 2",
        default_port: 5000,
    },
];

// ---------------------------------------------------------------------------
// 3. Audio Recovery Policy (`hw/audio_recovery_policy.hpp`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
pub struct CaptureChunkStats {
    pub max_abs: i32,
    pub min_sample: i32,
    pub max_sample: i32,
    pub sample_count: usize,
    pub hash: u64,
}

pub fn inspect_capture_chunk(samples: &[i16]) -> CaptureChunkStats {
    if samples.is_empty() {
        return CaptureChunkStats::default();
    }
    let mut stats = CaptureChunkStats {
        max_abs: 0,
        min_sample: samples[0] as i32,
        max_sample: samples[0] as i32,
        sample_count: samples.len(),
        hash: 14_695_981_039_346_656_037,
    };
    let step = (samples.len() / 1024).max(1);
    for (i, &s) in samples.iter().enumerate() {
        let v = s as i32;
        stats.min_sample = stats.min_sample.min(v);
        stats.max_sample = stats.max_sample.max(v);
        stats.max_abs = stats.max_abs.max(v.abs());
        if i % step == 0 {
            let u = s as u16;
            stats.hash ^= (u & 0xff) as u64;
            stats.hash = stats.hash.wrapping_mul(1_099_511_628_211);
            stats.hash ^= (u >> 8) as u64;
            stats.hash = stats.hash.wrapping_mul(1_099_511_628_211);
        }
    }
    stats
}

#[derive(Debug, Default, Clone)]
pub struct CaptureSignalMonitor {
    pub consecutive_zero_chunks: i32,
    pub consecutive_frozen_chunks: i32,
    pub consecutive_flat_chunks: i32,
    pub consecutive_live_chunks: i32,
    last_hash: u64,
    last_sample_count: usize,
    has_prev: bool,
}

impl CaptureSignalMonitor {
    pub const DEFAULT_STALL_LIMIT: i32 = 75;
    pub const HEALTHY_THRESHOLD: i32 = 5;

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn feed(&mut self, stats: CaptureChunkStats, mic_muted: bool) -> bool {
        if mic_muted || stats.sample_count == 0 {
            if stats.sample_count == 0 && !mic_muted {
                self.consecutive_zero_chunks += 1;
                self.consecutive_flat_chunks += 1;
                self.consecutive_live_chunks = 0;
                self.consecutive_frozen_chunks = 0;
                self.has_prev = false;
            } else {
                self.reset();
            }
            return false;
        }
        let is_zero = stats.max_abs == 0;
        let is_flat = stats.max_abs <= 1;
        let is_dc = stats.min_sample == stats.max_sample;
        let repeated = self.has_prev
            && stats.sample_count == self.last_sample_count
            && stats.hash == self.last_hash;
        self.last_hash = stats.hash;
        self.last_sample_count = stats.sample_count;
        self.has_prev = true;

        if is_zero {
            self.consecutive_zero_chunks += 1;
            self.consecutive_flat_chunks += 1;
            self.consecutive_frozen_chunks = 0;
            self.consecutive_live_chunks = 0;
            return false;
        }
        self.consecutive_zero_chunks = 0;
        if is_flat {
            self.consecutive_flat_chunks += 1;
        } else {
            self.consecutive_flat_chunks = 0;
        }
        if is_dc {
            self.consecutive_frozen_chunks += 1;
            self.consecutive_live_chunks = 0;
            return false;
        }
        if repeated {
            self.consecutive_frozen_chunks = if self.consecutive_frozen_chunks == 0 {
                2
            } else {
                self.consecutive_frozen_chunks + 1
            };
            self.consecutive_live_chunks = 0;
            return false;
        }
        self.consecutive_frozen_chunks = 0;
        if !is_flat {
            self.consecutive_live_chunks += 1;
            return self.consecutive_live_chunks == Self::HEALTHY_THRESHOLD;
        }
        self.consecutive_live_chunks = 0;
        false
    }

    pub fn stalled(&self, limit: i32) -> bool {
        self.consecutive_zero_chunks >= limit || self.consecutive_frozen_chunks >= limit
    }
}

// ---------------------------------------------------------------------------
// 4. ALSA Mixer & Startup Volume Policies
// ---------------------------------------------------------------------------

pub fn clamp_mixer_percent(pct: i32) -> i32 {
    pct.clamp(0, 100)
}

pub fn startup_volume_clamped(saved_pct: i32, max_startup_pct: i32, enabled: bool) -> i32 {
    let saved = clamp_mixer_percent(saved_pct);
    if !enabled {
        return saved;
    }
    saved.min(clamp_mixer_percent(max_startup_pct))
}

// ---------------------------------------------------------------------------
// 5. Recovery Budget (`system/stability.hpp`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct RecoveryBudget {
    pub failed_since: i64,
    pub healthy_since: i64,
    pub retry_at: i64,
    pub consecutive: u32,
    pub total: u32,
}

impl Default for RecoveryBudget {
    fn default() -> Self {
        Self {
            failed_since: -1,
            healthy_since: -1,
            retry_at: 0,
            consecutive: 0,
            total: 0,
        }
    }
}

impl RecoveryBudget {
    pub fn tick(&mut self, now: i64, eligible: bool, healthy: bool) -> bool {
        if !eligible {
            self.failed_since = -1;
            self.healthy_since = -1;
            return false;
        }
        if healthy {
            self.failed_since = -1;
            if self.healthy_since < 0 {
                self.healthy_since = now;
            }
            if now - self.healthy_since >= 60 {
                self.consecutive = 0;
                self.retry_at = 0;
            }
            return false;
        }
        self.healthy_since = -1;
        if self.failed_since < 0 {
            self.failed_since = now;
        }
        if now - self.failed_since < 20 || now < self.retry_at || self.consecutive >= 3 {
            return false;
        }
        self.retry_at = now + (30i64 << self.consecutive);
        self.consecutive += 1;
        self.total += 1;
        true
    }
}

// ---------------------------------------------------------------------------
// 6. Minimal MQTT v3.1.1 Packet Encoder (`net/mqtt_client.hpp`)
// ---------------------------------------------------------------------------

fn encode_remaining_len(mut len: usize, out: &mut Vec<u8>) {
    loop {
        let mut byte = (len % 128) as u8;
        len /= 128;
        if len > 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if len == 0 {
            break;
        }
    }
}

fn push_mqtt_str(s: &str, out: &mut Vec<u8>) {
    let bytes = s.as_bytes();
    let len = bytes.len().min(u16::MAX as usize) as u16;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&bytes[..len as usize]);
}

pub fn mqtt_encode_connect(client_id: &str, user: &str, pass: &str, keepalive_s: u16) -> Vec<u8> {
    let mut body = Vec::new();
    push_mqtt_str("MQTT", &mut body);
    body.push(4); // MQTT v3.1.1
    let mut flags = 0x02u8; // Clean session
    if !user.is_empty() {
        flags |= 0x80;
    }
    if !pass.is_empty() {
        flags |= 0x40;
    }
    body.push(flags);
    body.extend_from_slice(&keepalive_s.to_be_bytes());
    push_mqtt_str(client_id, &mut body);
    if !user.is_empty() {
        push_mqtt_str(user, &mut body);
    }
    if !pass.is_empty() {
        push_mqtt_str(pass, &mut body);
    }
    let mut pkt = vec![0x10];
    encode_remaining_len(body.len(), &mut pkt);
    pkt.extend(body);
    pkt
}

pub fn mqtt_encode_publish(topic: &str, payload: &[u8], retain: bool) -> Vec<u8> {
    let mut body = Vec::new();
    push_mqtt_str(topic, &mut body);
    body.extend_from_slice(payload);
    let mut pkt = vec![if retain { 0x31 } else { 0x30 }];
    encode_remaining_len(body.len(), &mut pkt);
    pkt.extend(body);
    pkt
}

pub fn mqtt_encode_subscribe(packet_id: u16, topic: &str, qos: u8) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&packet_id.to_be_bytes());
    push_mqtt_str(topic, &mut body);
    body.push(qos.min(2));
    let mut pkt = vec![0x82];
    encode_remaining_len(body.len(), &mut pkt);
    pkt.extend(body);
    pkt
}

pub fn mqtt_pingreq() -> [u8; 2] {
    [0xC0, 0x00]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matches_spotify_and_upgrades_soundcloud() {
        let req = SpotifyTrackRequest {
            title: "Believer".into(),
            artist: "Imagine Dragons".into(),
            ..Default::default()
        };
        assert_eq!(req.search_term(), "track:Believer artist:Imagine Dragons");
        assert!(spotify_track_matches(
            &req,
            "Believer (Remix)",
            &["Imagine Dragons"]
        ));
        assert!(!spotify_track_matches(&req, "Thunder", &["Imagine Dragons"]));
        assert_eq!(
            soundcloud_upgrade_artwork_url("https://i1.sndcdn.com/art-large.jpg"),
            "https://i1.sndcdn.com/art-t500x500.jpg"
        );
        let sc = json!({
            "media": {"transcodings": [
                {"url": "https://sc/snip", "snipped": true, "format": {"protocol": "progressive", "mime_type": "audio/mpeg"}},
                {"url": "https://sc/full", "snipped": false, "preset": "mp3_160k", "format": {"protocol": "hls", "mime_type": "audio/mp4"}}
            ]}
        });
        assert_eq!(
            soundcloud_select_best_transcoding(&sc).url,
            "https://sc/full"
        );
    }

    #[test]
    fn audio_recovery_and_startup_volume() {
        let mut mon = CaptureSignalMonitor::default();
        let zero = inspect_capture_chunk(&[0i16; 32]);
        for _ in 0..75 {
            assert!(!mon.feed(zero, false));
        }
        assert!(mon.stalled(75));
        assert_eq!(startup_volume_clamped(80, 35, true), 35);
        assert_eq!(startup_volume_clamped(20, 35, true), 20);
        assert_eq!(startup_volume_clamped(80, 35, false), 80);
    }

    #[test]
    fn recovery_budget_and_mqtt_packets() {
        let mut b = RecoveryBudget::default();
        assert!(!b.tick(0, true, false));
        assert!(!b.tick(10, true, false));
        assert!(b.tick(20, true, false));
        assert!(!b.tick(40, true, false));
        assert!(b.tick(50, true, false));

        let conn = mqtt_encode_connect("atri", "u", "p", 60);
        assert_eq!(conn[0], 0x10);
        let pub_p = mqtt_encode_publish("zigbee/0x1/set", b"{\"state\":\"ON\"}", true);
        assert_eq!(pub_p[0], 0x31);
        let sub = mqtt_encode_subscribe(1, "zigbee/#", 0);
        assert_eq!(sub[0], 0x82);
        assert_eq!(mqtt_pingreq(), [0xC0, 0x00]);
    }
}

// ---------------------------------------------------------------------------
// 7. Playback Gap Keepalive Policy (`hw/playback_gap_policy.hpp`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackGapAction {
    DrainTail,
    WarmIdle,
    CloseStream,
}

#[derive(Debug, Default, Clone)]
pub struct PlaybackKeepaliveTracker {
    pub empty_ms: i32,
    pub tail_reported_done: bool,
}

impl PlaybackKeepaliveTracker {
    pub const STREAM_WARMUP_MS: i32 = 25;
    pub const TAIL_DRAIN_MS: i32 = 200;
    pub const WARM_KEEPALIVE_MS: i32 = 600;

    pub fn on_real_audio(&mut self) {
        self.empty_ms = 0;
        self.tail_reported_done = false;
    }

    pub fn on_empty_step(&mut self, step_ms: i32) -> PlaybackGapAction {
        self.empty_ms += step_ms.max(1);
        if self.empty_ms <= Self::TAIL_DRAIN_MS {
            PlaybackGapAction::DrainTail
        } else if self.empty_ms <= Self::WARM_KEEPALIVE_MS {
            PlaybackGapAction::WarmIdle
        } else {
            PlaybackGapAction::CloseStream
        }
    }

    pub fn consume_tail_done_edge(&mut self) -> bool {
        if self.empty_ms > Self::TAIL_DRAIN_MS && !self.tail_reported_done {
            self.tail_reported_done = true;
            true
        } else {
            false
        }
    }
}

pub fn librespot_args(device_name: &str, bitrate: u16) -> Vec<String> {
    let br = match bitrate {
        96 | 160 | 320 => bitrate,
        _ => 320,
    };
    vec![
        "--name".to_string(),
        device_name.to_string(),
        "--backend".to_string(),
        "alsa".to_string(),
        "--bitrate".to_string(),
        br.to_string(),
        "--initial-volume".to_string(),
        "50".to_string(),
        "--disable-audio-cache".to_string(),
    ]
}

pub fn shairport_args(device_name: &str) -> Vec<String> {
    vec![
        "-a".to_string(),
        device_name.to_string(),
        "-o".to_string(),
        "alsa".to_string(),
    ]
}
