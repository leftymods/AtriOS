//! Network, Smart Home & Media routing policies ported from Olegu621/OPENSTATION:
//! - `known_dns_servers`: curated Smart DNS / DoH servers for RU/geo-blocked AI & media APIs
//! - `choose_music_service`: pure playback/transport service selection policy
//! - `zigbee`: Zigbee HA Trust Center Link Key & IEEE 64-bit hex/endian helpers
//! - `wyoming`: Home Assistant Wyoming Protocol JSON-header + binary payload framing (:10700)

use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// 1. Smart DNS / DoH server registry (from smart_dns.hpp)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct DnsServerSpec {
    pub host: &'static str,
    pub ping_target: &'static str,
    pub label: &'static str,
    pub is_smart_dns: bool,
    pub doh_url: Option<&'static str>,
    pub resolver_ips: &'static [&'static str],
}

pub fn known_dns_servers() -> &'static [DnsServerSpec] {
    &[
        DnsServerSpec {
            host: "free.pereval.top",
            ping_target: "153.80.200.170",
            label: "Перевал Smart DNS",
            is_smart_dns: true,
            doh_url: Some("https://free.pereval.top/dns-query"),
            resolver_ips: &["153.80.200.170"],
        },
        DnsServerSpec {
            host: "dns.malw.link",
            ping_target: "179.254.166.171",
            label: "Malw DNS",
            is_smart_dns: true,
            doh_url: None,
            resolver_ips: &["179.254.166.171", "164.5.224.81"],
        },
        DnsServerSpec {
            host: "xbox-dns.ru",
            ping_target: "111.88.96.56",
            label: "Xbox DNS",
            is_smart_dns: true,
            doh_url: Some("https://xbox-dns.ru/dns-query"),
            resolver_ips: &["111.88.96.56", "111.88.96.57", "111.88.96.54", "111.88.96.55"],
        },
        DnsServerSpec {
            host: "dns.geohide.ru",
            ping_target: "5.175.161.3",
            label: "GeoHide DNS",
            is_smart_dns: true,
            doh_url: Some("https://dns.geohide.ru/dns-query"),
            resolver_ips: &["5.175.161.3", "193.233.112.67", "37.221.93.141", "45.131.64.204"],
        },
        DnsServerSpec {
            host: "dns.comss.one",
            ping_target: "dns.comss.one",
            label: "Comss DNS",
            is_smart_dns: true,
            doh_url: Some("https://dns.comss.one/dns-query"),
            resolver_ips: &["45.8.146.108", "45.8.146.110", "91.107.124.176"],
        },
        DnsServerSpec {
            host: "one.one.one.one",
            ping_target: "1.1.1.1",
            label: "Cloudflare",
            is_smart_dns: false,
            doh_url: Some("https://cloudflare-dns.com/dns-query"),
            resolver_ips: &["1.1.1.1", "1.0.0.1"],
        },
        DnsServerSpec {
            host: "dns.google",
            ping_target: "8.8.8.8",
            label: "Google",
            is_smart_dns: false,
            doh_url: Some("https://dns.google/dns-query"),
            resolver_ips: &["8.8.8.8", "8.8.4.4"],
        },
        DnsServerSpec {
            host: "dns.quad9.net",
            ping_target: "9.9.9.9",
            label: "Quad9",
            is_smart_dns: false,
            doh_url: Some("https://dns.quad9.net/dns-query"),
            resolver_ips: &["9.9.9.9", "149.112.112.112"],
        },
    ]
}

// ---------------------------------------------------------------------------
// 2. MusicRouter pure selection policy (from music_router.hpp)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerState {
    Idle,
    Playing,
    Paused,
    Unknown,
}

#[derive(Debug, Clone)]
pub struct MusicServiceEntry {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub state: PlayerState,
}

pub fn is_transport_action(action: &str) -> bool {
    matches!(
        action,
        "next"
            | "prev"
            | "pause"
            | "stop"
            | "play"
            | "play_pause"
            | "seek"
            | "like"
            | "dislike"
            | "shuffle"
            | "shuffle_on"
            | "shuffle_off"
    )
}

/// Never silently guess another player when state is unknown or ambiguous.
pub fn choose_music_service<'a>(
    services: &'a [MusicServiceEntry],
    selected: &str,
    explicit_service: Option<&str>,
    action: &str,
    locked: bool,
) -> Result<&'a str, &'static str> {
    let transport = is_transport_action(action);
    if locked && !transport {
        return services
            .iter()
            .find(|s| s.id == selected)
            .map(|s| s.id.as_str())
            .ok_or("selected_service_unavailable");
    }
    if let Some(exp) = explicit_service.filter(|s| !s.is_empty()) {
        if let Some(exact) = services.iter().find(|s| s.id == exp) {
            return Ok(exact.id.as_str());
        }
        let matches: Vec<&str> = services
            .iter()
            .filter(|s| s.name == exp || s.aliases.iter().any(|a| a == exp))
            .map(|s| s.id.as_str())
            .collect();
        return match matches.len() {
            1 => Ok(matches[0]),
            0 => Err("service_unavailable"),
            _ => Err("ambiguous_service"),
        };
    }
    if !transport {
        return services
            .iter()
            .find(|s| s.id == selected)
            .map(|s| s.id.as_str())
            .ok_or("selected_service_unavailable");
    }
    if services.iter().any(|s| s.state == PlayerState::Unknown) {
        return Err("player_state_unknown");
    }
    let playing: Vec<&str> = services
        .iter()
        .filter(|s| s.state == PlayerState::Playing)
        .map(|s| s.id.as_str())
        .collect();
    if !playing.is_empty() {
        return if playing.len() == 1 {
            Ok(playing[0])
        } else {
            Err("ambiguous_player")
        };
    }
    let paused: Vec<&str> = services
        .iter()
        .filter(|s| s.state == PlayerState::Paused)
        .map(|s| s.id.as_str())
        .collect();
    match paused.len() {
        1 => Ok(paused[0]),
        0 => Err("no_active_player"),
        _ => Err("ambiguous_player"),
    }
}

// ---------------------------------------------------------------------------
// 3. Zigbee protocol helpers (from zigbee_protocol.hpp)
// ---------------------------------------------------------------------------

/// Standard Zigbee HA / 3.0 Trust Center Link Key ("ZigBeeAlliance09").
pub const ZIGBEE_DEFAULT_TC_LINK_KEY: [u8; 16] = [
    0x5A, 0x69, 0x67, 0x42, 0x65, 0x65, 0x41, 0x6C,
    0x6C, 0x69, 0x61, 0x6E, 0x63, 0x65, 0x30, 0x39,
];

pub fn zigbee_ieee_to_hex(ieee_le: u64) -> String {
    format!("0x{ieee_le:016x}")
}

pub fn zigbee_hex_to_ieee(s: &str) -> Option<u64> {
    let trimmed = s
        .trim()
        .strip_prefix("0x")
        .or_else(|| s.trim().strip_prefix("0X"))
        .unwrap_or(s.trim());
    let clean: String = trimmed
        .chars()
        .filter(|c| !matches!(c, ':' | '-' | ' '))
        .collect();
    if clean.is_empty() || clean.len() > 16 {
        return None;
    }
    u64::from_str_radix(&clean, 16).ok()
}

// ---------------------------------------------------------------------------
// 4. Home Assistant Wyoming Protocol framing (from wyoming_server.hpp)
// ---------------------------------------------------------------------------

pub const WYOMING_DEFAULT_PORT: u16 = 10700;

/// Encode a Wyoming event frame: `<json-header>\n<data><payload>`.
pub fn encode_wyoming_frame(event_type: &str, data: &Value, payload: &[u8]) -> Vec<u8> {
    let data_bytes = if data.is_null() {
        Vec::new()
    } else {
        serde_json::to_vec(data).unwrap_or_default()
    };
    let mut header = json!({
        "type": event_type,
        "version": "1.5.0",
    });
    if !data_bytes.is_empty() {
        header["data_length"] = json!(data_bytes.len());
    }
    if !payload.is_empty() {
        header["payload_length"] = json!(payload.len());
    }
    let mut out = serde_json::to_vec(&header).unwrap_or_default();
    out.push(b'\n');
    out.extend_from_slice(&data_bytes);
    out.extend_from_slice(payload);
    out
}

/// Decode a single Wyoming frame from the front of `buf`.
/// Returns `(event_type, data_json, payload, bytes_consumed)`.
pub fn decode_wyoming_frame(buf: &[u8]) -> Option<(String, Value, Vec<u8>, usize)> {
    let nl = buf.iter().position(|&b| b == b'\n')?;
    let header: Value = serde_json::from_slice(&buf[..nl]).ok()?;
    let event_type = header.get("type")?.as_str()?.to_string();
    let data_len = header
        .get("data_length")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let payload_len = header
        .get("payload_length")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let total = nl + 1 + data_len + payload_len;
    if buf.len() < total {
        return None;
    }
    let data = if data_len > 0 {
        serde_json::from_slice(&buf[nl + 1..nl + 1 + data_len]).unwrap_or(Value::Null)
    } else {
        header.get("data").cloned().unwrap_or(Value::Null)
    };
    let payload = buf[nl + 1 + data_len..total].to_vec();
    Some((event_type, data, payload, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_registry_has_smart_dns_entries() {
        let servers = known_dns_servers();
        assert!(servers.iter().any(|s| s.is_smart_dns && s.doh_url.is_some()));
        assert!(servers.iter().any(|s| !s.is_smart_dns && s.host == "one.one.one.one"));
    }

    #[test]
    fn music_router_rejects_unknown_and_ambiguous_states() {
        let svcs = vec![
            MusicServiceEntry {
                id: "ymusic".into(),
                name: "Яндекс Музыка".into(),
                aliases: vec!["яндекс".into()],
                state: PlayerState::Playing,
            },
            MusicServiceEntry {
                id: "spotify".into(),
                name: "Spotify".into(),
                aliases: vec!["спотифай".into()],
                state: PlayerState::Unknown,
            },
        ];
        assert_eq!(
            choose_music_service(&svcs, "ymusic", None, "next", false),
            Err("player_state_unknown")
        );
        assert_eq!(
            choose_music_service(&svcs, "ymusic", Some("спотифай"), "play", false),
            Ok("spotify")
        );
    }

    #[test]
    fn zigbee_ieee_hex_roundtrip() {
        let ieee = 0x0015_8d00_04ab_cdefu64;
        let hex = zigbee_ieee_to_hex(ieee);
        assert_eq!(hex, "0x00158d0004abcdef");
        assert_eq!(zigbee_hex_to_ieee(&hex), Some(ieee));
        assert_eq!(zigbee_hex_to_ieee("00:15:8d:00:04:ab:cd:ef"), Some(ieee));
    }

    #[test]
    fn wyoming_frame_roundtrip() {
        let pcm = vec![1u8, 2, 3, 4];
        let frame = encode_wyoming_frame("audio-chunk", &json!({"rate": 16000}), &pcm);
        let (ty, data, payload, consumed) = decode_wyoming_frame(&frame).unwrap();
        assert_eq!(ty, "audio-chunk");
        assert_eq!(data["rate"], 16000);
        assert_eq!(payload, pcm);
        assert_eq!(consumed, frame.len());
    }
}
