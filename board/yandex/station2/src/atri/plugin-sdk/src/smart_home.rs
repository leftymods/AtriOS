//! OpenStation Smart Home / Home Assistant integration helpers ported to Rust.
//!
//! Covers:
//! - Home Assistant domain/entity validation, Cyrillic-aware case-insensitive search,
//!   `/api/states` parser, and `/api/services` validation (from `net/ha_client.hpp`).
//! - Smart Home sensor measurements, range validation, rule/action validation,
//!   localized Russian reading formatting, and HA-to-measurement conversion
//!   (from `system/smart_home.hpp` / `smart_home.cpp`).
//!
//! Pure logic only (no direct device or network I/O).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HaConfig {
    pub url: String,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HaEntity {
    pub entity_id: String,
    pub domain: String,
    pub name: String,
    pub state: String,
    pub area: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness_pct: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_temperature: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    pub device_class: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Measurement {
    /// Format: `zb:0x<16-hex>/<metric>` or `ha:<domain>.<id>/<metric>`
    pub key: String,
    pub label: String,
    pub value: f64,
    pub at: i64,
}

pub fn ha_is_supported_domain(domain: &str, include_assistant_domains: bool) -> bool {
    const UI_DOMAINS: &[&str] = &[
        "light",
        "switch",
        "fan",
        "cover",
        "climate",
        "vacuum",
        "media_player",
        "scene",
        "script",
        "sensor",
        "binary_sensor",
    ];
    if UI_DOMAINS.contains(&domain) {
        return true;
    }
    if include_assistant_domains {
        const EXTRA_DOMAINS: &[&str] = &[
            "automation",
            "input_boolean",
            "button",
            "lock",
            "humidifier",
            "water_heater",
        ];
        return EXTRA_DOMAINS.contains(&domain);
    }
    false
}

pub fn ha_charset_ok(s: &str, allow_dot_digits: bool) -> bool {
    if s.is_empty() || s.len() > 128 {
        return false;
    }
    s.bytes().all(|b| {
        b.is_ascii_lowercase()
            || b == b'_'
            || (allow_dot_digits && (b.is_ascii_digit() || b == b'.'))
    })
}

/// Lowercases ASCII and Cyrillic (`А-Я` -> `а-я`, `Ё` -> `ё`) matching OpenStation's `ha_utf8_lower`.
pub fn ha_utf8_lower(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let lower = match ch {
            'A'..='Z' => (ch as u8 - b'A' + b'a') as char,
            '\u{0401}' => '\u{0451}', // Ё -> ё
            '\u{0410}'..='\u{042F}' => char::from_u32(ch as u32 + 0x20).unwrap_or(ch),
            _ => ch,
        };
        out.push(lower);
    }
    out
}

pub fn ha_contains_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    ha_utf8_lower(haystack).contains(needle_lower)
}

pub fn ha_assistant_sensor_allowed(
    domain: &str,
    device_class: &str,
    has_explicit_filter: bool,
) -> bool {
    if has_explicit_filter {
        return true;
    }
    match domain {
        "sensor" => matches!(
            device_class,
            "temperature" | "humidity" | "illuminance" | "battery" | "power" | "energy"
        ),
        "binary_sensor" => matches!(
            device_class,
            "door"
                | "window"
                | "motion"
                | "occupancy"
                | "presence"
                | "smoke"
                | "gas"
                | "moisture"
        ),
        _ => true,
    }
}

pub fn ha_validate_config(cfg: &HaConfig) -> Result<(), (&'static str, &'static str)> {
    if cfg.url.is_empty() || cfg.token.is_empty() {
        return Err(("not_configured", "Home Assistant URL or token is empty"));
    }
    if !cfg.url.starts_with("http://") && !cfg.url.starts_with("https://") {
        return Err((
            "bad_url",
            "homeAssistant.url must start with http:// or https://",
        ));
    }
    Ok(())
}

pub fn ha_normalized_base_url(url: &str) -> String {
    url.trim_end_matches('/').to_string()
}

/// Parses Home Assistant `/api/states` JSON array into filtered `HaEntity` records.
/// Returns `(entities, total_matched)`.
pub fn ha_parse_entities(
    raw_body: &str,
    domain_filter: &str,
    query_filter: &str,
    for_assistant: bool,
    max_items: usize,
) -> Result<(Vec<HaEntity>, usize), (&'static str, &'static str)> {
    let states: Value =
        serde_json::from_str(raw_body).map_err(|_| ("bad_response", "invalid JSON"))?;
    let arr = states
        .as_array()
        .ok_or(("bad_response", "expected JSON array"))?;

    let dfilt = ha_utf8_lower(domain_filter.trim());
    let qfilt = ha_utf8_lower(query_filter.trim());
    let has_explicit_filter = !dfilt.is_empty() || !qfilt.is_empty();

    let mut out = Vec::new();
    let mut total_matched = 0usize;

    for st in arr {
        let Some(id) = st.get("entity_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(dot) = id.find('.') else {
            continue;
        };
        let domain = &id[..dot];
        if !ha_is_supported_domain(domain, for_assistant) {
            continue;
        }
        if !dfilt.is_empty() && ha_utf8_lower(domain) != dfilt {
            continue;
        }

        let attrs = st.get("attributes").and_then(Value::as_object);
        let attr_str = |k: &str| -> &str {
            attrs
                .and_then(|m| m.get(k))
                .and_then(Value::as_str)
                .unwrap_or("")
        };

        let dc = attr_str("device_class");
        if !for_assistant {
            if domain == "sensor" && dc != "temperature" && dc != "humidity" {
                continue;
            }
            if domain == "binary_sensor" && !matches!(dc, "door" | "window" | "motion") {
                continue;
            }
        } else if !ha_assistant_sensor_allowed(domain, dc, has_explicit_filter) {
            continue;
        }

        let friendly = attr_str("friendly_name");
        let name = if friendly.is_empty() { id } else { friendly };
        let area = {
            let a = attr_str("area");
            if a.is_empty() {
                attr_str("area_id")
            } else {
                a
            }
        };

        if !qfilt.is_empty()
            && !ha_contains_ci(id, &qfilt)
            && !ha_contains_ci(name, &qfilt)
            && !ha_contains_ci(area, &qfilt)
            && !ha_contains_ci(domain, &qfilt)
            && !ha_contains_ci(dc, &qfilt)
        {
            continue;
        }

        total_matched += 1;
        if max_items > 0 && out.len() >= max_items {
            continue;
        }

        let state = st
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let brightness_pct = if domain == "light" {
            attrs
                .and_then(|m| m.get("brightness"))
                .and_then(Value::as_f64)
                .map(|b| (b / 255.0 * 100.0).round() as i64)
        } else {
            None
        };
        let (temperature, current_temperature) = if domain == "climate" {
            (
                attrs
                    .and_then(|m| m.get("temperature"))
                    .and_then(Value::as_f64),
                attrs
                    .and_then(|m| m.get("current_temperature"))
                    .and_then(Value::as_f64),
            )
        } else {
            (None, None)
        };
        let unit = {
            let u = attr_str("unit_of_measurement");
            if u.is_empty() {
                None
            } else {
                Some(u.to_string())
            }
        };

        out.push(HaEntity {
            entity_id: id.to_string(),
            domain: domain.to_string(),
            name: name.to_string(),
            state,
            area: area.to_string(),
            brightness_pct,
            temperature,
            current_temperature,
            unit,
            device_class: dc.to_string(),
        });
    }

    Ok((out, total_matched))
}

/// Validates and builds the JSON payload for Home Assistant `/api/services/{domain}/{service}`.
pub fn ha_build_service_body(
    domain: &str,
    service: &str,
    entity_id: &str,
    data_obj: Option<&Value>,
    allow_assistant_domains: bool,
) -> Result<Value, &'static str> {
    if !(ha_is_supported_domain(domain, allow_assistant_domains) || domain == "homeassistant") {
        return Err("domain not allowed");
    }
    if !ha_charset_ok(service, false) {
        return Err("invalid service");
    }
    if !ha_charset_ok(entity_id, true) || !entity_id.contains('.') {
        return Err("invalid entity_id");
    }

    let mut body = match data_obj.and_then(Value::as_object) {
        Some(map) => Value::Object(map.clone()),
        None => json!({}),
    };
    body["entity_id"] = Value::String(entity_id.to_string());
    Ok(body)
}

fn id_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn text_ok(s: &str, limit: usize) -> bool {
    !s.is_empty()
        && s.len() <= limit
        && !s.starts_with(' ')
        && !s.ends_with(' ')
        && s.bytes().all(|b| b >= 32)
}

fn zb_id(id: &str) -> bool {
    id.len() == 21
        && id.starts_with("zb:0x")
        && id.as_bytes()[5..]
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
}

fn ha_domain_of(id: &str) -> Option<&str> {
    let rest = id.strip_prefix("ha:")?;
    let dot = rest.find('.')?;
    let obj = &rest[dot + 1..];
    if !id_ok(obj) {
        return None;
    }
    Some(&rest[..dot])
}

fn metric_of(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

fn is_numeric_metric(m: &str) -> bool {
    matches!(m, "temperature" | "humidity" | "power" | "energy")
}

pub fn sensor_key_valid(s: &str) -> bool {
    let Some(cut) = s.find('/') else {
        return false;
    };
    if s[cut + 1..].contains('/') {
        return false;
    }
    let id = &s[..cut];
    let m = &s[cut + 1..];
    if !is_numeric_metric(m) && !matches!(m, "open" | "motion" | "on" | "battery" | "light") {
        return false;
    }
    zb_id(id)
        || matches!(
            ha_domain_of(id),
            Some("sensor" | "binary_sensor" | "switch" | "light" | "fan")
        )
}

pub fn in_range(metric: &str, x: f64) -> bool {
    if !x.is_finite() {
        return false;
    }
    match metric {
        "temperature" => (-100.0..=200.0).contains(&x),
        "humidity" | "battery" => (0.0..=100.0).contains(&x),
        "power" => (-100_000.0..=100_000.0).contains(&x) && x != -32768.0,
        "energy" | "light" => (0.0..1e10).contains(&x),
        _ => x == 0.0 || x == 1.0,
    }
}

pub fn valid_step(step: &Value) -> bool {
    let op = step.get("op").and_then(Value::as_str).unwrap_or("");
    let target = step.get("target").and_then(Value::as_str).unwrap_or("");
    let num = step.get("value").and_then(Value::as_f64);
    let is_percent = || {
        num.is_some_and(|v| v.is_finite() && (0.0..=100.0).contains(&v) && v.fract() == 0.0)
    };
    match op {
        "volume" => is_percent(),
        "matrix" | "say" => {
            let text = step.get("text").and_then(Value::as_str).unwrap_or("");
            text_ok(text, 160)
        }
        "read" => sensor_key_valid(target),
        "animation" => matches!(
            target,
            "face_cat" | "face_robot" | "face_classic" | "face_kawaii" | "wind" | "sea_storm"
        ),
        _ => {
            if target.ends_with(".all") {
                return false;
            }
            match op {
                "scene" => ha_domain_of(target) == Some("scene"),
                "brightness" => {
                    is_percent() && (zb_id(target) || ha_domain_of(target) == Some("light"))
                }
                "color" => {
                    zb_id(target)
                        && num.is_some_and(|v| {
                            v.is_finite()
                                && (0.0..=0x00ff_ffff as f64).contains(&v)
                                && v.fract() == 0.0
                        })
                }
                "on" | "off" => {
                    zb_id(target)
                        || matches!(ha_domain_of(target), Some("light" | "switch" | "fan"))
                }
                _ => false,
            }
        }
    }
}

pub fn valid_rule(rule: &Value) -> bool {
    let id = rule.get("id").and_then(Value::as_str).unwrap_or("");
    let name = rule.get("name").and_then(Value::as_str).unwrap_or("");
    let enabled = rule.get("enabled").and_then(Value::as_bool);
    if !id_ok(id) || !text_ok(name, 80) || enabled.is_none() {
        return false;
    }

    let trigger = rule.get("trigger").and_then(Value::as_str).unwrap_or("");
    match trigger {
        "time" => {
            let t = rule.get("time").and_then(Value::as_str).unwrap_or("");
            let bytes = t.as_bytes();
            if bytes.len() != 5 || bytes[2] != b':' {
                return false;
            }
            if !bytes[..2].iter().all(u8::is_ascii_digit)
                || !bytes[3..].iter().all(u8::is_ascii_digit)
            {
                return false;
            }
            if &t[..2] > "23" || &t[3..] > "59" {
                return false;
            }
            let days = rule.get("days").and_then(Value::as_i64).unwrap_or(0);
            if !(1..=127).contains(&days) {
                return false;
            }
        }
        "manual" => {}
        _ => {
            let source = rule.get("source").and_then(Value::as_str).unwrap_or("");
            if !sensor_key_valid(source) {
                return false;
            }
            let m = metric_of(source);
            if matches!(m, "open" | "motion" | "on") {
                if !matches!(trigger, "rise" | "fall") {
                    return false;
                }
            } else {
                let threshold = rule
                    .get("threshold")
                    .and_then(Value::as_f64)
                    .unwrap_or(f64::NAN);
                if !matches!(trigger, "above" | "below") || !in_range(m, threshold) {
                    return false;
                }
            }
        }
    }

    let Some(actions) = rule.get("actions").and_then(Value::as_array) else {
        return false;
    };
    (1..=10).contains(&actions.len()) && actions.iter().all(valid_step)
}

pub fn reading_text(m: &Measurement) -> String {
    match metric_of(&m.key) {
        "motion" => {
            if m.value != 0.0 {
                "ДВИЖЕНИЕ".into()
            } else {
                "ПОКОЙ".into()
            }
        }
        "open" => {
            if m.value != 0.0 {
                "ОТКРЫТО".into()
            } else {
                "ЗАКРЫТО".into()
            }
        }
        "on" => {
            if m.value != 0.0 {
                "ВКЛ".into()
            } else {
                "ВЫКЛ".into()
            }
        }
        "energy" => format!("{:.3} КВТ Ч", m.value),
        "temperature" => format!("{:.1} C", m.value),
        "power" => format!("{:.1} ВТ", m.value),
        "light" => format!("{:.1} ЛК", m.value),
        _ => format!("{:.1}%", m.value),
    }
}

/// Converts normalized `HaEntity` snapshots into Smart Home `Measurement` records.
pub fn from_ha(entities: &[HaEntity], now: i64) -> Vec<Measurement> {
    let mut out = Vec::new();
    for e in entities {
        let id = format!("ha:{}", e.entity_id);
        let Some(d) = ha_domain_of(&id) else {
            continue;
        };
        let mut dc = e.device_class.as_str();
        let unit = e.unit.as_deref().unwrap_or("");
        let x = if d == "sensor" {
            let Ok(mut val) = e.state.parse::<f64>() else {
                continue;
            };
            if !val.is_finite() {
                continue;
            }
            match dc {
                "temperature" if unit == "°F" => val = (val - 32.0) * 5.0 / 9.0,
                "temperature" if unit != "°C" && unit != "C" => continue,
                "power" if unit == "kW" => val *= 1000.0,
                "power" if unit != "W" => continue,
                "energy" if unit == "Wh" => val /= 1000.0,
                "energy" if unit != "kWh" => continue,
                "humidity" if unit != "%" => continue,
                _ => {}
            }
            if !is_numeric_metric(dc) {
                continue;
            }
            val
        } else {
            let val = match e.state.as_str() {
                "on" => 1.0,
                "off" => 0.0,
                _ => continue,
            };
            if matches!(d, "switch" | "fan" | "light") {
                dc = "on";
            } else if d == "binary_sensor" && matches!(dc, "door" | "window" | "opening") {
                dc = "open";
            } else if d == "binary_sensor" && matches!(dc, "motion" | "occupancy" | "presence") {
                dc = "motion";
            } else {
                continue;
            }
            val
        };

        if in_range(dc, x) {
            out.push(Measurement {
                key: format!("{id}/{dc}"),
                label: e.name.clone(),
                value: x,
                at: now,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_and_charset_validation() {
        assert!(ha_is_supported_domain("light", false));
        assert!(!ha_is_supported_domain("lock", false));
        assert!(ha_is_supported_domain("lock", true));
        assert!(ha_charset_ok("light.living_room_1", true));
        assert!(!ha_charset_ok("light.living_room_1", false));
        assert!(!ha_charset_ok("Light.Bad", true));
        assert!(!ha_charset_ok("", true));
    }

    #[test]
    fn cyrillic_case_folding_and_search() {
        assert_eq!(
            ha_utf8_lower("СВЕТ В ГОСТИНОЙ Ёлка ABC"),
            "свет в гостиной ёлка abc"
        );
        assert!(ha_contains_ci("Лампа на Кухне", "кухн"));
        assert!(ha_contains_ci("Ёлочная гирлянда", "ёлоч"));
        assert!(!ha_contains_ci("Лампа в спальне", "кухн"));
    }

    #[test]
    fn parses_ha_states_and_converts_measurements() {
        let raw = r#"[
            {"entity_id":"light.hall","state":"on","attributes":{"friendly_name":"Коридор","brightness":128}},
            {"entity_id":"sensor.temp_f","state":"68","attributes":{"friendly_name":"Улица","device_class":"temperature","unit_of_measurement":"°F"}},
            {"entity_id":"sensor.ignored","state":"42","attributes":{"device_class":"pressure","unit_of_measurement":"hPa"}},
            {"entity_id":"binary_sensor.door","state":"on","attributes":{"friendly_name":"Дверь","device_class":"door"}}
        ]"#;
        let (ents, total) = ha_parse_entities(raw, "", "", false, 10).unwrap();
        assert_eq!(total, 3);
        assert_eq!(ents[0].brightness_pct, Some(50));
        let ms = from_ha(&ents, 1_700_000_000);
        assert_eq!(ms.len(), 3);
        assert_eq!(ms[0].key, "ha:light.hall/on");
        assert_eq!(reading_text(&ms[0]), "ВКЛ");
        assert!((ms[1].value - 20.0).abs() < 0.01);
        assert_eq!(reading_text(&ms[1]), "20.0 C");
        assert_eq!(reading_text(&ms[2]), "ОТКРЫТО");
    }

    #[test]
    fn validates_service_body_and_rules() {
        let body = ha_build_service_body(
            "light",
            "turn_on",
            "light.hall",
            Some(&json!({"brightness_pct": 40})),
            false,
        )
        .unwrap();
        assert_eq!(body["entity_id"], "light.hall");
        assert_eq!(body["brightness_pct"], 40);
        assert!(ha_build_service_body("script", "run", "bad id", None, false).is_err());
        assert!(ha_build_service_body("lock", "unlock", "lock.front", None, false).is_err());
        assert!(ha_build_service_body("lock", "unlock", "lock.front", None, true).is_ok());

        let rule = json!({
            "id": "morning_light",
            "name": "Утренний свет",
            "enabled": true,
            "trigger": "time",
            "time": "07:30",
            "days": 31,
            "actions": [
                {"op": "on", "target": "ha:light.hall"},
                {"op": "say", "text": "Доброе утро"}
            ]
        });
        assert!(valid_rule(&rule));

        let bad_all = json!({
            "id": "bad_rule",
            "name": "All blocked",
            "enabled": true,
            "trigger": "manual",
            "actions": [{"op": "off", "target": "ha:light.all"}]
        });
        assert!(!valid_rule(&bad_all));
    }

    #[test]
    fn validates_sensor_keys_and_config() {
        assert!(sensor_key_valid("zb:0x00158d0001234567/temperature"));
        assert!(sensor_key_valid("ha:sensor.living_room/humidity"));
        assert!(!sensor_key_valid("ha:climate.room/temperature"));
        assert!(!sensor_key_valid("zb:0x123/temperature"));
        assert!(ha_validate_config(&HaConfig {
            url: "".into(),
            token: "tok".into(),
        })
        .is_err());
        assert!(ha_validate_config(&HaConfig {
            url: "ftp://ha.local".into(),
            token: "tok".into(),
        })
        .is_err());
        assert_eq!(
            ha_normalized_base_url("http://homeassistant.local:8123///"),
            "http://homeassistant.local:8123"
        );
    }
}
