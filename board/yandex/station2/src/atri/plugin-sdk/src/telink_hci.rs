//! Telink Zigbee NCP HCI framing, Home Assistant MQTT Auto-Discovery,
//! bidirectional HA <-> Android sync snapshot, offline edge-automation presets,
//! and safe `gateway.ybl` firmware validation for `YNDXstationMAX53`.
//!
//! Hardware reference (`os/zigbee/ZIGBEE.md`):
//! - UART: `/dev/ttyAML2` at `115200 8N1`
//! - GPIOs: `zb-reset` (`GPIOX_16`), `zb-boot` (`GPIOX_10`)
//! - Bootloader (`zb-boot=1` + reset): `Yandex Bootloader v1.0.02` (`1. upload ybl / 2. run`)
//! - Firmware container: `gateway.ybl` (header `25 a0 01 30`, marker `KNLT`)

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// ---------------------------------------------------------------------------
// 1. Telink HCI Frame Codec (0x55 ... len/cmd/crc ... 0xAA)
// ---------------------------------------------------------------------------

pub const TELINK_SOF: u8 = 0x55;
pub const TELINK_EOF: u8 = 0xAA;

pub const TELINK_CMD_SYS_RESET: u16 = 0x0001;
pub const TELINK_CMD_GET_NWK_INFO: u16 = 0x0004;
pub const TELINK_CMD_FORM_NETWORK: u16 = 0x0005;
pub const TELINK_CMD_PERMIT_JOIN: u16 = 0x0006;
pub const TELINK_CMD_LEAVE_NETWORK: u16 = 0x0007;
pub const TELINK_CMD_ZCL_ONOFF: u16 = 0x0100;
pub const TELINK_CMD_ZCL_LEVEL: u16 = 0x0101;
pub const TELINK_RSP_DEVICE_ANNOUNCE: u16 = 0x8002;
pub const TELINK_RSP_ATTR_REPORT: u16 = 0x8010;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelinkFrame {
    pub cmd: u16,
    pub payload: Vec<u8>,
}

pub fn telink_crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in bytes {
        crc ^= b;
    }
    crc
}

/// Encodes a Telink HCI frame: `[0x55, cmd_lo, cmd_hi, len_lo, len_hi, crc8, ...payload, 0xAA]`.
pub fn telink_encode_frame(cmd: u16, payload: &[u8]) -> Vec<u8> {
    let len = payload.len().min(u16::MAX as usize);
    let header = [
        (cmd & 0xFF) as u8,
        (cmd >> 8) as u8,
        (len & 0xFF) as u8,
        (len >> 8) as u8,
    ];
    let mut crc = telink_crc8(&header);
    for &b in &payload[..len] {
        crc ^= b;
    }
    let mut out = Vec::with_capacity(7 + len);
    out.push(TELINK_SOF);
    out.extend_from_slice(&header);
    out.push(crc);
    out.extend_from_slice(&payload[..len]);
    out.push(TELINK_EOF);
    out
}

/// Decodes one Telink HCI frame from a byte slice, returning `(frame, bytes_consumed)`.
pub fn telink_decode_frame(buf: &[u8]) -> Option<(TelinkFrame, usize)> {
    let start = buf.iter().position(|&b| b == TELINK_SOF)?;
    let slice = &buf[start..];
    if slice.len() < 7 {
        return None;
    }
    let cmd = u16::from_le_bytes([slice[1], slice[2]]);
    let len = u16::from_le_bytes([slice[3], slice[4]]) as usize;
    let total = 7 + len;
    if slice.len() < total {
        return None;
    }
    if slice[total - 1] != TELINK_EOF {
        return None;
    }
    let rx_crc = slice[5];
    let payload = &slice[6..6 + len];
    let mut calc = telink_crc8(&slice[1..5]);
    for &b in payload {
        calc ^= b;
    }
    if calc != rx_crc {
        return None;
    }
    Some((
        TelinkFrame {
            cmd,
            payload: payload.to_vec(),
        },
        start + total,
    ))
}

pub fn telink_cmd_permit_join(duration_s: u8) -> Vec<u8> {
    telink_encode_frame(TELINK_CMD_PERMIT_JOIN, &[duration_s])
}

pub fn telink_cmd_zcl_onoff(short_addr: u16, endpoint: u8, on: bool) -> Vec<u8> {
    let mut p = Vec::with_capacity(4);
    p.extend_from_slice(&short_addr.to_le_bytes());
    p.push(endpoint);
    p.push(if on { 1 } else { 0 });
    telink_encode_frame(TELINK_CMD_ZCL_ONOFF, &p)
}

// ---------------------------------------------------------------------------
// 2. Home Assistant MQTT Auto-Discovery for Speaker-Paired Zigbee Devices
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZigbeeDeviceInfo {
    pub ieee: String,       // e.g. "0x00158d0001234567"
    pub name: String,       // e.g. "Датчик двери"
    pub ha_component: String, // "light" | "switch" | "sensor" | "binary_sensor"
    pub device_class: String, // "door" | "motion" | "temperature" | "humidity" | ""
    pub model: String,
    pub manufacturer: String,
    pub state: String,      // "on" | "off" | "22.5"
    pub last_seen_ts: i64,
    pub origin: String,     // "speaker_zigbee" | "home_assistant"
}

/// Builds `(discovery_topic, discovery_payload_json)` for Home Assistant MQTT Auto-Discovery.
/// Every Zigbee device paired on the speaker automatically appears in Home Assistant.
pub fn build_ha_mqtt_discovery(dev: &ZigbeeDeviceInfo) -> (String, Value) {
    let clean_id = dev
        .ieee
        .trim_start_matches("0x")
        .trim_start_matches("zb:")
        .to_ascii_lowercase();
    let uid = format!("atrios_zb_{clean_id}");
    let component = match dev.ha_component.as_str() {
        "light" | "switch" | "sensor" | "binary_sensor" => dev.ha_component.as_str(),
        _ => "sensor",
    };
    let topic = format!("homeassistant/{component}/{uid}/config");
    let state_topic = format!("atrios/zigbee/{clean_id}/state");
    let cmd_topic = format!("atrios/zigbee/{clean_id}/set");

    let mut payload = json!({
        "name": dev.name,
        "unique_id": uid,
        "state_topic": state_topic,
        "device": {
            "identifiers": [uid],
            "name": dev.name,
            "model": if dev.model.is_empty() { "AtriOS Zigbee Device" } else { &dev.model },
            "manufacturer": if dev.manufacturer.is_empty() { "AtriOS" } else { &dev.manufacturer },
            "via_device": "atrios_station_max",
        },
        "availability": [{
            "topic": "atrios/zigbee/bridge/state",
            "payload_available": "online",
            "payload_not_available": "offline",
        }],
    });
    if matches!(component, "light" | "switch") {
        payload["command_topic"] = Value::String(cmd_topic);
        payload["payload_on"] = json!("ON");
        payload["payload_off"] = json!("OFF");
    }
    if !dev.device_class.is_empty() {
        payload["device_class"] = Value::String(dev.device_class.clone());
    }
    (topic, payload)
}

// ---------------------------------------------------------------------------
// 3. Bidirectional Sync Snapshot (Speaker Zigbee <-> Home Assistant <-> App)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartHomeSyncSnapshot {
    pub updated_ts: i64,
    pub zigbee_ready: bool,
    pub zigbee_chip: String,
    pub zigbee_uart: String,
    pub ha_connected: bool,
    pub permit_join_active: bool,
    pub devices: Vec<ZigbeeDeviceInfo>,
}

impl SmartHomeSyncSnapshot {
    /// Merges speaker-paired Zigbee devices and Home Assistant entities cleanly by ID,
    /// keeping the newest `last_seen_ts` when the same device exists on both sides.
    pub fn merge_devices(
        speaker_zb: &[ZigbeeDeviceInfo],
        ha_devices: &[ZigbeeDeviceInfo],
    ) -> Vec<ZigbeeDeviceInfo> {
        use std::collections::BTreeMap;
        let mut map: BTreeMap<String, ZigbeeDeviceInfo> = BTreeMap::new();
        for d in speaker_zb.iter().chain(ha_devices.iter()) {
            let key = d.ieee.to_ascii_lowercase();
            match map.get(&key) {
                Some(prev) if prev.last_seen_ts > d.last_seen_ts => {}
                _ => {
                    map.insert(key, d.clone());
                }
            }
        }
        map.into_values().collect()
    }
}

// ---------------------------------------------------------------------------
// 4. Offline Edge-Automation Presets
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeAutomationPreset {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub trigger_class: &'static str,
    pub action: &'static str,
}

pub const EDGE_AUTOMATION_PRESETS: &[EdgeAutomationPreset] = &[
    EdgeAutomationPreset {
        id: "night_motion_ring",
        title: "Ночная подсветка по движению",
        description: "Датчик движения → мягкое свечение кольца /dev/fb2 ночью",
        trigger_class: "motion",
        action: "ring_soft_warm",
    },
    EdgeAutomationPreset {
        id: "door_voice_alert",
        title: "Оповещение об открытии двери",
        description: "Открытие двери/окна → голосовое «Открыта входная дверь» + пауза музыки",
        trigger_class: "door",
        action: "speak_and_pause",
    },
    EdgeAutomationPreset {
        id: "zigbee_knob_control",
        title: "Кнопка / крутилка Zigbee",
        description: "Управление громкостью, паузой, «Моей волной» и режимом кольца",
        trigger_class: "button",
        action: "media_control",
    },
];

// ---------------------------------------------------------------------------
// 5. Safe `gateway.ybl` Container Verification (from `ZIGBEE.md`)
// ---------------------------------------------------------------------------

pub const YBL_KNOWN_DUMP_SHA256: &str =
    "9953d249c0715eb804edbbfa37a47ee269122dafd467c522f8f81c238855ce23";
pub const YBL_KNOWN_OTA_5000001119_SHA256: &str =
    "db5c363e52cbb0ef80b2c2702765a7c08f813de72728ab9994fceb0610cda89f";
pub const YBL_HEADER_MAGIC: [u8; 4] = [0x25, 0xA0, 0x01, 0x30];
pub const YBL_MARKER: &[u8; 4] = b"KNLT";

pub fn validate_ybl_container(data: &[u8]) -> Result<(), &'static str> {
    if data.len() < 64 * 1024 || data.len() > 512 * 1024 {
        return Err("invalid ybl size");
    }
    if data[..4] != YBL_HEADER_MAGIC {
        return Err("bad ybl header magic");
    }
    let search_end = data.len().min(4096);
    if !data[..search_end].windows(4).any(|w| w == YBL_MARKER) {
        return Err("missing KNLT Telink firmware marker");
    }
    Ok(())
}

pub fn is_known_ybl_sha256(hex: &str) -> bool {
    let h = hex.trim().to_ascii_lowercase();
    h == YBL_KNOWN_DUMP_SHA256 || h == YBL_KNOWN_OTA_5000001119_SHA256
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telink_frame_roundtrip_and_crc() {
        let encoded = telink_cmd_zcl_onoff(0x1234, 1, true);
        let (decoded, consumed) = telink_decode_frame(&encoded).unwrap();
        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded.cmd, TELINK_CMD_ZCL_ONOFF);
        assert_eq!(decoded.payload, vec![0x34, 0x12, 1, 1]);

        let mut bad = encoded.clone();
        bad[5] ^= 0xFF;
        assert!(telink_decode_frame(&bad).is_none());
    }

    #[test]
    fn ha_mqtt_discovery_and_bidirectional_merge() {
        let zb = ZigbeeDeviceInfo {
            ieee: "0x00158d0001234567".into(),
            name: "Лампа в комнате".into(),
            ha_component: "light".into(),
            device_class: "".into(),
            model: "LED Bulb".into(),
            manufacturer: "Aqara".into(),
            state: "on".into(),
            last_seen_ts: 100,
            origin: "speaker_zigbee".into(),
        };
        let (topic, cfg) = build_ha_mqtt_discovery(&zb);
        assert_eq!(topic, "homeassistant/light/atrios_zb_00158d0001234567/config");
        assert_eq!(cfg["command_topic"], "atrios/zigbee/00158d0001234567/set");

        let mut newer_ha = zb.clone();
        newer_ha.state = "off".into();
        newer_ha.last_seen_ts = 200;
        newer_ha.origin = "home_assistant".into();
        let merged = SmartHomeSyncSnapshot::merge_devices(&[zb], &[newer_ha]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].state, "off");
        assert_eq!(merged[0].origin, "home_assistant");
    }

    #[test]
    fn validates_ybl_container_and_known_hashes() {
        let mut buf = vec![0u8; 174_384];
        buf[..4].copy_from_slice(&YBL_HEADER_MAGIC);
        buf[32..36].copy_from_slice(YBL_MARKER);
        assert!(validate_ybl_container(&buf).is_ok());
        buf[0] = 0x00;
        assert!(validate_ybl_container(&buf).is_err());
        assert!(is_known_ybl_sha256(YBL_KNOWN_DUMP_SHA256));
        assert!(is_known_ybl_sha256(YBL_KNOWN_OTA_5000001119_SHA256));
        assert!(!is_known_ybl_sha256("deadbeef"));
    }
}

pub const SMARTHOME_SYNC_FILE: &str = "/var/run/atrios/smarthome_sync.json";
pub const SCENARIOS_FILE: &str = "/var/lib/atrios/atri/scenarios.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartHomeScenario {
    pub id: String,
    pub title: String,
    pub trigger: String,
    pub action: String,
    pub mode: String, // "offline" | "online"
    pub enabled: bool,
}

pub fn load_scenarios(path: &str) -> Vec<SmartHomeScenario> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<SmartHomeScenario>>(&s).ok())
        .unwrap_or_default()
}

pub fn save_scenarios(path: &str, scenarios: &[SmartHomeScenario]) -> std::io::Result<()> {
    let tmp = format!("{path}.tmp");
    let data = serde_json::to_string_pretty(scenarios)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

pub fn save_sync_snapshot(path: &str, snapshot: &SmartHomeSyncSnapshot) -> std::io::Result<()> {
    let tmp = format!("{path}.tmp");
    let data = serde_json::to_string_pretty(snapshot)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}
