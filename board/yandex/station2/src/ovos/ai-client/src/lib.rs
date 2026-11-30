#[allow(dead_code)]
#[path = "../../../atrios_runtime/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "../../../atrios_runtime/sys.rs"]
mod sys;
#[allow(dead_code)]
#[path = "../../../atrios_runtime/https.rs"]
mod https;

use json::{obj, Json};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const CONFIG_FILE: &str = "/var/lib/atrios/ai.json";
const PLUGIN_SETTINGS_FILE: &str = "/var/lib/atrios/ovos/plugin-settings.json";
const MAX_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_TEXT_BYTES: usize = 16 * 1024;
const MAX_AUDIO_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct AiClient {
    base_url: String,
    ca_file: Option<String>,
    token: String,
}

impl AiClient {
    pub fn load() -> Result<Self, String> {
        let legacy = read_private_json(CONFIG_FILE)?.unwrap_or_else(|| obj(vec![]));
        let settings = read_private_json(PLUGIN_SETTINGS_FILE)?
            .and_then(|root| root.get("plugins").cloned())
            .and_then(|plugins| plugins.get("ovos-persona").cloned())
            .unwrap_or_else(|| obj(vec![]));
        let configured_server = settings.get_str("endpoint").filter(|value| !value.trim().is_empty())
            .or_else(|| legacy.get_str("server"));
        let server = configured_server
            .unwrap_or("https://ai.leftymods.tech")
            .trim()
            .trim_end_matches('/')
            .to_string();
        if !server.starts_with("https://")
            || server.contains('@')
            || server.contains(char::is_whitespace)
            || server.contains("localhost")
            || server.contains("127.0.0.1")
            || server.contains("192.168.")
            || server.contains("10.")
        {
            return Err("AI server must be a public HTTPS URL".into());
        }
        let token = settings.get_str("api_token").filter(|value| !value.is_empty())
            .or_else(|| legacy.get_str("token"))
            .unwrap_or("").trim().to_string();
        if token.is_empty() || token.len() > 4096 || token.contains(char::is_whitespace) {
            return Err("AI authentication token is missing or invalid".into());
        }
        let ca_file = legacy
            .get_str("ca_file")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        Ok(Self { base_url: server, ca_file, token })
    }

    fn auth_header(&self) -> String {
        format!("Bearer {}", self.token)
    }

    pub fn chat(&self, utterance: &str) -> Result<(String, String), String> {
        self.chat_cancellable(utterance, &|| false)
    }

    pub fn chat_cancellable(
        &self,
        utterance: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(String, String), String> {
        let query = utterance.trim();
        if query.is_empty() || query.len() > MAX_TEXT_BYTES {
            return Err("recognized request is empty or too long".into());
        }
        let context = obj(vec![
            ("source", Json::Str("ovos-persona".into())),
            ("device", obj(vec![("model", Json::Str("YNDX-0053 MAX".into()))])),
        ]);
        let payload = obj(vec![
            ("text", Json::Str(query.to_string())),
            ("context", context),
        ]);
        let auth = self.auth_header();
        let headers = [("Authorization", auth.as_str())];
        let reply = https::request_json(
            &format!("{}/chat", self.base_url),
            Some(&payload),
            &headers,
            self.ca_file.as_deref(),
            30,
            1024 * 1024,
            Some(cancel),
        )?;
        let answer = reply
            .get_str("text")
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= MAX_TEXT_BYTES)
            .ok_or_else(|| "AI returned an empty or oversized response".to_string())?
            .to_string();
        let emotion = reply
            .get_str("emotion")
            .filter(|s| s.len() <= 32 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
            .unwrap_or("neutral")
            .to_string();
        Ok((answer, emotion))
    }

    pub fn synthesize(&self, text: &str, emotion: &str) -> Result<Vec<u8>, String> {
        self.synthesize_cancellable(text, emotion, &|| false)
    }

    pub fn synthesize_cancellable(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        if text.trim().is_empty() || text.len() > MAX_TEXT_BYTES {
            return Err("speech text is empty or too long".into());
        }
        let payload = obj(vec![
            ("text", Json::Str(text.to_string())),
            ("emotion", Json::Str(emotion.to_string())),
            ("speaker", Json::Str("AtriVoice".into())),
        ])
        .to_string_compact();
        let auth = self.auth_header();
        let headers = [
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/json"),
            ("Accept", "audio/wav"),
        ];
        let wav = https::request_bytes(
            &format!("{}/tts", self.base_url),
            Some(payload.as_bytes()),
            &headers,
            self.ca_file.as_deref(),
            30,
            MAX_AUDIO_BYTES,
            Some(cancel),
        )?;
        if wav.len() <= 44 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
            return Err("AI TTS returned an invalid WAV file".into());
        }
        Ok(wav)
    }
}

fn read_private_json(path: &str) -> Result<Option<Json>, String> {
    let path_ref = Path::new(path);
    let metadata = match fs::symlink_metadata(path_ref) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("cannot inspect {path}: {error}")),
    };
    if !metadata.file_type().is_file() || metadata.uid() != 0
        || metadata.mode() & 0o077 != 0 || metadata.len() > MAX_CONFIG_BYTES
    {
        return Err(format!("{path} must be a root-owned private regular file"));
    }
    let text = fs::read_to_string(path_ref).map_err(|error| format!("cannot read {path}: {error}"))?;
    Json::parse(&text).map(Some).map_err(|_| format!("{path} is not valid JSON"))
}
