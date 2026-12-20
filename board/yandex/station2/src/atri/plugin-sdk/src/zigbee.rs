//! Complete Zigbee stack primitives ported from Olegu621/OPENSTATION
//! (`zigbee_color.hpp`, `zigbee_probe_policy.hpp`, `zigbee_protocol.hpp`, `zigbee_mqtt.hpp`):
//! - HDLC framing with CRC-16/X25 FCS + Spinel `CMD_PROP_VALUE_GET` / `PROP_NCP_VERSION`
//! - CIE xy <-> sRGB D65 color conversions (ZCL CurrentX / CurrentY scaled by 2^16)
//! - PCBA board Zigbee detection (`YNDX-00053` `bp` model 53)
//! - MQTT command parser (`zigbee/<ieee>/set|set_mode|set_temp`) with HA OFF-payload guard

use serde_json::Value;

// ---------------------------------------------------------------------------
// 1. Spinel / HDLC framing (CRC-16/X25 FCS)
// ---------------------------------------------------------------------------

pub const HDLC_FLAG: u8 = 0x7E;
pub const HDLC_ESC: u8 = 0x7D;
pub const HDLC_ESC_XOR: u8 = 0x20;
pub const SPINEL_PROP_PROTOCOL_VERSION: u32 = 0x0000;
pub const SPINEL_PROP_NCP_VERSION: u32 = 0x0002;
pub const SPINEL_PROP_SRC_MATCH_EXT: u32 = 0x1305;

pub fn hdlc_crc16_x25(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0x8408;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

pub fn encode_hdlc_frame(payload: &[u8]) -> Vec<u8> {
    let crc = hdlc_crc16_x25(payload);
    let mut out = Vec::with_capacity(payload.len() + 6);
    out.push(HDLC_FLAG);
    for &b in payload.iter().chain(&crc.to_le_bytes()) {
        if matches!(b, HDLC_FLAG | HDLC_ESC | 0x11 | 0x13 | 0x18) {
            out.push(HDLC_ESC);
            out.push(b ^ HDLC_ESC_XOR);
        } else {
            out.push(b);
        }
    }
    out.push(HDLC_FLAG);
    out
}

pub fn decode_hdlc_frame(raw: &[u8]) -> Option<Vec<u8>> {
    let start = raw.iter().position(|&b| b == HDLC_FLAG)?;
    let mut unescaped = Vec::new();
    let mut esc = false;
    for &b in &raw[start + 1..] {
        if b == HDLC_FLAG {
            if unescaped.len() >= 3 {
                break;
            }
            unescaped.clear();
            esc = false;
            continue;
        }
        if esc {
            unescaped.push(b ^ HDLC_ESC_XOR);
            esc = false;
        } else if b == HDLC_ESC {
            esc = true;
        } else {
            unescaped.push(b);
        }
    }
    if unescaped.len() < 3 {
        return None;
    }
    let body_len = unescaped.len() - 2;
    let body = &unescaped[..body_len];
    let fcs = u16::from_le_bytes([unescaped[body_len], unescaped[body_len + 1]]);
    if hdlc_crc16_x25(body) != fcs {
        return None;
    }
    Some(body.to_vec())
}

// ---------------------------------------------------------------------------
// 2. CIE xy <-> sRGB D65 color conversion (from zigbee_color.hpp)
// ---------------------------------------------------------------------------

pub fn rgb_to_xy(rgb: u32) -> (u16, u16) {
    let linear = |v: u32| -> f64 {
        let c = (v & 255) as f64 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let r = linear(rgb >> 16);
    let g = linear(rgb >> 8);
    let b = linear(rgb);
    let x = 0.4124564 * r + 0.3575761 * g + 0.1804375 * b;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = 0.0193339 * r + 0.1191920 * g + 0.9503041 * b;
    let sum = x + y + z;
    if sum == 0.0 {
        return (0, 0);
    }
    (
        (65536.0 * x / sum).round().clamp(0.0, 65535.0) as u16,
        (65536.0 * y / sum).round().clamp(0.0, 65535.0) as u16,
    )
}

pub fn xy_to_rgb(x: i32, y: i32) -> Option<u32> {
    if x < 0 || y <= 0 || x > 0xFEFF || y > 0xFEFF || x + y > 65536 {
        return None;
    }
    let z = (65536 - x - y) as f64;
    let (xf, yf) = (x as f64, y as f64);
    let r = 3.2404542 * xf - 1.5371385 * yf - 0.4985314 * z;
    let g = -0.9692660 * xf + 1.8760108 * yf + 0.0415560 * z;
    let b = 0.0556434 * xf - 0.2040259 * yf + 1.0572252 * z;
    let top = r.max(g).max(b);
    if top <= 0.0 {
        return None;
    }
    let ch = |v: f64| -> u32 {
        let c = (v / top).max(0.0);
        let s = if c <= 0.0031308 {
            12.92 * c
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (255.0 * s).round().clamp(0.0, 255.0) as u32
    };
    Some((ch(r) << 16) | (ch(g) << 8) | ch(b))
}

// ---------------------------------------------------------------------------
// 3. PCBA board Zigbee detection (from zigbee_probe_policy.hpp)
// ---------------------------------------------------------------------------

pub fn parse_pcba_has_zigbee(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("\"zigbee\"") {
        return true;
    }
    // Check for base board "name":"bp" with "model":53 (YNDX-00053)
    if let Ok(v) = serde_json::from_str::<Value>(&lower) {
        let check = |obj: &Value| -> bool {
            obj.get("name").and_then(Value::as_str) == Some("bp")
                && obj.get("model").and_then(Value::as_i64) == Some(53)
        };
        if check(&v) {
            return true;
        }
        if let Some(arr) = v.as_array() {
            return arr.iter().any(check);
        }
    }
    false
}

// ---------------------------------------------------------------------------
// 4. MQTT command parser (from zigbee_mqtt.hpp)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZigbeeMqttAction {
    Power(&'static str), // "on" | "off" | "toggle"
    HvacMode(u8),        // 0=off, 1=auto, 3=cool, 4=heat
    TargetTempTenths(i32),
    BrightnessPct(u8),
}

pub fn parse_zigbee_mqtt_command(topic: &str, payload: &str) -> Option<(String, Vec<ZigbeeMqttAction>)> {
    let rest = topic.strip_prefix("zigbee/")?;
    let (ieee, cmd) = rest.split_once('/')?;
    if ieee.is_empty() {
        return None;
    }
    let mut actions = Vec::new();
    let parse_mode = |s: &str| -> Option<ZigbeeMqttAction> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Some(ZigbeeMqttAction::HvacMode(0)),
            "auto" => Some(ZigbeeMqttAction::HvacMode(1)),
            "cool" => Some(ZigbeeMqttAction::HvacMode(3)),
            "heat" => Some(ZigbeeMqttAction::HvacMode(4)),
            _ => None,
        }
    };
    let parse_temp = |s: &str| -> Option<ZigbeeMqttAction> {
        let val: f64 = s.trim().parse().ok()?;
        if (5.0..=45.0).contains(&val) {
            Some(ZigbeeMqttAction::TargetTempTenths((val * 10.0 + 0.5) as i32))
        } else {
            None
        }
    };
    match cmd {
        "set_mode" => {
            if let Some(m) = parse_mode(payload) {
                actions.push(m);
            }
        }
        "set_temp" => {
            if let Some(t) = parse_temp(payload) {
                actions.push(t);
            }
        }
        "set" => {
            if let Ok(v) = serde_json::from_str::<Value>(payload) {
                if let Some(obj) = v.as_object() {
                    let st = obj.get("state").and_then(Value::as_str).unwrap_or("");
                    if st.eq_ignore_ascii_case("off") {
                        // Ignore retained brightness/color in OFF payloads so lamp stays off
                        actions.push(ZigbeeMqttAction::Power("off"));
                        return Some((ieee.to_string(), actions));
                    }
                    if st.eq_ignore_ascii_case("on") {
                        actions.push(ZigbeeMqttAction::Power("on"));
                    } else if st.eq_ignore_ascii_case("toggle") {
                        actions.push(ZigbeeMqttAction::Power("toggle"));
                    }
                    if let Some(br) = obj.get("brightness").and_then(Value::as_i64) {
                        if (0..=254).contains(&br) {
                            let pct = if br == 0 {
                                0
                            } else {
                                ((br * 100 + 127) / 254).max(1) as u8
                            };
                            actions.push(ZigbeeMqttAction::BrightnessPct(pct));
                        }
                    }
                    return Some((ieee.to_string(), actions));
                }
            }
            match payload.trim().to_ascii_lowercase().as_str() {
                "on" => actions.push(ZigbeeMqttAction::Power("on")),
                "off" => actions.push(ZigbeeMqttAction::Power("off")),
                "toggle" => actions.push(ZigbeeMqttAction::Power("toggle")),
                other => {
                    if let Some(m) = parse_mode(other).or_else(|| parse_temp(other)) {
                        actions.push(m);
                    }
                }
            }
        }
        _ => return None,
    }
    Some((ieee.to_string(), actions))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdlc_frame_roundtrip_and_crc_validation() {
        let payload = [0x81u8, 0x02, SPINEL_PROP_NCP_VERSION as u8];
        let encoded = encode_hdlc_frame(&payload);
        assert_eq!(encoded.first(), Some(&HDLC_FLAG));
        assert_eq!(encoded.last(), Some(&HDLC_FLAG));
        assert_eq!(decode_hdlc_frame(&encoded).as_deref(), Some(&payload[..]));
    }

    #[test]
    fn cie_xy_rgb_roundtrip_preserves_red_hue() {
        let (x, y) = rgb_to_xy(0xFF0000);
        let rgb = xy_to_rgb(x as i32, y as i32).unwrap();
        assert!((rgb >> 16) > 220);
        assert!(((rgb >> 8) & 0xFF) < 40);
    }

    #[test]
    fn pcba_detects_yndx_00053() {
        assert!(parse_pcba_has_zigbee(r#"[{"name":"bp","model":53}]"#));
        assert!(parse_pcba_has_zigbee(r#"{"zigbee":true}"#));
        assert!(!parse_pcba_has_zigbee(r#"[{"name":"bp","model":52}]"#));
    }

    #[test]
    fn mqtt_off_payload_ignores_retained_brightness() {
        let (ieee, acts) = parse_zigbee_mqtt_command(
            "zigbee/0x00158d0004abcdef/set",
            r#"{"state":"OFF","brightness":200}"#,
        )
        .unwrap();
        assert_eq!(ieee, "0x00158d0004abcdef");
        assert_eq!(acts, vec![ZigbeeMqttAction::Power("off")]);
    }
}
