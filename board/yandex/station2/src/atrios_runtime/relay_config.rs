use std::fs;
use std::path::Path;

use crate::https::{migrate_legacy_url, require_https};
use crate::json::{obj, Json};
use crate::sys::atomic_write_bytes;

const CONFIG_FILE: &str = "/var/lib/atrios/relay.json";
const LEGACY_CONFIG_FILE: &str = "/var/lib/atrios/ai.json";
const LEGACY_ETC_CONFIG_FILE: &str = "/etc/atrios/atriai.json";
const DEFAULT_GATEWAY: &str = "https://ai.leftymods.tech";

#[derive(Clone, Debug)]
pub struct RelayConfig {
    pub server: String,
    pub ca_file: String,
    pub token: String,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            server: DEFAULT_GATEWAY.into(),
            ca_file: String::new(),
            token: String::new(),
        }
    }
}

pub fn load_config() -> RelayConfig {
    let mut config = RelayConfig::default();
    let data = fs::read_to_string(CONFIG_FILE)
        .or_else(|_| fs::read_to_string(LEGACY_CONFIG_FILE))
        .or_else(|_| fs::read_to_string(LEGACY_ETC_CONFIG_FILE));
    if let Ok(text) = data {
        if let Ok(json) = Json::parse(&text) {
            if let Some(server) = json.get_str("server").or_else(|| json.get_str("gateway")) {
                config.server = migrate_legacy_url(server);
            }
            if let Some(ca_file) = json.get_str("ca_file") {
                config.ca_file = ca_file.to_string();
            }
            if let Some(token) = json.get_str("token") {
                config.token = token.to_string();
            }
        }
    }
    if require_https(&config.server).is_err() {
        eprintln!("[relay] invalid gateway URL; using the default HTTPS gateway");
        config.server = DEFAULT_GATEWAY.into();
    }
    config
}

pub fn save_config(config: &RelayConfig) -> Result<(), String> {
    require_https(&config.server)?;
    if config.token.len() > 8192 || config.ca_file.len() > 1024 {
        return Err("Relay credentials or CA path exceed the allowed size".into());
    }
    let body = format!("{}\n", obj(vec![
        ("server", Json::Str(config.server.trim_end_matches('/').to_string())),
        ("ca_file", Json::Str(config.ca_file.clone())),
        ("token", Json::Str(config.token.clone())),
    ]).to_string_pretty());
    atomic_write_bytes(Path::new(CONFIG_FILE), body.as_bytes(), 0o600, true)
        .map_err(|error| error.to_string())
}
