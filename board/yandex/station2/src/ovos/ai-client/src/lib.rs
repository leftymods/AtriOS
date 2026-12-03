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

const OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";
const DEFAULT_OPENROUTER_MODEL: &str = "google/gemini-2.5-flash";
const DEFAULT_OPENROUTER_TTS_MODEL: &str = "elevenlabs/eleven-v4-turbo";
const DEFAULT_TTS_VOICE: &str = "alloy";

const SYSTEM_PROMPT_RU: &str = "Ты — Атри, умная голосовая колонка и дружелюбный ассистент. Отвечай кратко (1-3 предложения), живым разговорным русским языком, без списков, звёздочек и markdown. В самом начале ответа всегда ставь ровно один тег эмоции в квадратных скобках: [emotion:neutral], [emotion:happy], [emotion:sad], [emotion:angry] или [emotion:whisper]. Например: [emotion:happy] Привет! Чем могу помочь?";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiProvider {
    OpenRouter,
    OpenAiCompat,
    Atri,
}

#[derive(Clone, Debug)]
pub struct AiClient {
    provider: AiProvider,
    base_url: String,
    model: String,
    tts_provider: String,
    tts_model: String,
    tts_voice: String,
    ca_file: Option<String>,
    token: String,
}

impl AiClient {
    pub fn load() -> Result<Self, String> {
        let legacy = read_private_json(CONFIG_FILE)?.unwrap_or_else(|| obj(vec![]));
        let all_plugins = read_private_json(PLUGIN_SETTINGS_FILE)?
            .and_then(|root| root.get("plugins").cloned())
            .unwrap_or_else(|| obj(vec![]));
        let persona = all_plugins
            .get("ovos-persona")
            .cloned()
            .unwrap_or_else(|| obj(vec![]));
        let tts = all_plugins
            .get("ovos-tts-audio")
            .cloned()
            .unwrap_or_else(|| obj(vec![]));

        let token = persona
            .get_str("api_token")
            .filter(|v| !v.trim().is_empty())
            .or_else(|| legacy.get_str("token"))
            .unwrap_or("")
            .trim()
            .to_string();
        if token.is_empty() || token.len() > 4096 || token.contains(char::is_whitespace) {
            return Err("AI authentication token is missing or invalid".into());
        }

        let configured_provider = persona
            .get_str("provider")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(if token.starts_with("sk-or-") { "openrouter" } else { "atri" });

        let configured_server = persona
            .get_str("endpoint")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .or_else(|| legacy.get_str("server").map(str::trim).filter(|v| !v.is_empty()));

        let (provider, server) = match configured_provider {
            "openrouter" => (
                AiProvider::OpenRouter,
                configured_server
                    .unwrap_or(OPENROUTER_BASE_URL)
                    .trim_end_matches('/')
                    .to_string(),
            ),
            "openai_compat" => (
                AiProvider::OpenAiCompat,
                configured_server
                    .unwrap_or(OPENROUTER_BASE_URL)
                    .trim_end_matches('/')
                    .to_string(),
            ),
            _ => {
                let srv = configured_server
                    .unwrap_or("https://ai.leftymods.tech")
                    .trim_end_matches('/')
                    .to_string();
                if srv.contains("openrouter.ai") || token.starts_with("sk-or-") {
                    (AiProvider::OpenRouter, srv)
                } else {
                    (AiProvider::Atri, srv)
                }
            }
        };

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

        let model = persona
            .get_str("model")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(DEFAULT_OPENROUTER_MODEL)
            .to_string();

        let tts_provider = tts
            .get_str("tts_provider")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(match provider {
                AiProvider::OpenRouter | AiProvider::OpenAiCompat => "openrouter",
                AiProvider::Atri => "atri",
            })
            .to_string();

        let tts_model = tts
            .get_str("tts_model")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(DEFAULT_OPENROUTER_TTS_MODEL)
            .to_string();

        let tts_voice = tts
            .get_str("tts_voice")
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(DEFAULT_TTS_VOICE)
            .to_string();

        let ca_file = legacy
            .get_str("ca_file")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        Ok(Self {
            provider,
            base_url: server,
            model,
            tts_provider,
            tts_model,
            tts_voice,
            ca_file,
            token,
        })
    }

    pub fn tts_provider(&self) -> &str {
        &self.tts_provider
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
        match self.provider {
            AiProvider::OpenRouter | AiProvider::OpenAiCompat => {
                self.chat_openai_compat(query, cancel)
            }
            AiProvider::Atri => self.chat_atri_legacy(query, cancel),
        }
    }

    fn chat_openai_compat(
        &self,
        query: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(String, String), String> {
        let messages = Json::Arr(vec![
            obj(vec![
                ("role", Json::Str("system".into())),
                ("content", Json::Str(SYSTEM_PROMPT_RU.into())),
            ]),
            obj(vec![
                ("role", Json::Str("user".into())),
                ("content", Json::Str(query.to_string())),
            ]),
        ]);
        let payload = obj(vec![
            ("model", Json::Str(self.model.clone())),
            ("messages", messages),
            ("max_tokens", Json::Num(240.0)),
            ("temperature", Json::Num(0.7)),
        ]);
        let auth = self.auth_header();
        let headers = [
            ("Authorization", auth.as_str()),
            ("HTTP-Referer", "https://atrios.local"),
            ("X-Title", "AtriOS Station"),
        ];
        let url = if self.base_url.ends_with("/chat/completions") {
            self.base_url.clone()
        } else {
            format!("{}/chat/completions", self.base_url)
        };
        let reply = https::request_json(
            &url,
            Some(&payload),
            &headers,
            self.ca_file.as_deref(),
            30,
            1024 * 1024,
            Some(cancel),
        )?;
        let raw_content = reply
            .get("choices")
            .and_then(|c| c.as_arr())
            .and_then(|arr| arr.first())
            .and_then(|first| first.get("message"))
            .and_then(|msg| msg.get_str("content"))
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= MAX_TEXT_BYTES)
            .ok_or_else(|| "OpenRouter returned an empty response".to_string())?;
        Ok(extract_emotion_tag(raw_content))
    }

    fn chat_atri_legacy(
        &self,
        query: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(String, String), String> {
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
        if self.tts_provider == "local" {
            return Err("local TTS selected".into());
        }
        if self.tts_provider == "openrouter"
            || matches!(self.provider, AiProvider::OpenRouter | AiProvider::OpenAiCompat)
        {
            self.synthesize_openrouter(text, emotion, cancel)
        } else {
            self.synthesize_atri_legacy(text, emotion, cancel)
        }
    }

    fn synthesize_openrouter(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
        let model_lower = self.tts_model.to_lowercase();
        let is_tag_model = model_lower.contains("eleven")
            || model_lower.contains("fish")
            || model_lower.contains("voxtral");
        let styled_input = if is_tag_model {
            match emotion {
                "whisper" => format!("[whispering] {text}"),
                "happy" | "excited" => format!("[excited] {text}"),
                "sad" => format!("[sighing] {text}"),
                _ => text.to_string(),
            }
        } else {
            text.to_string()
        };

        let instructions = match emotion {
            "happy" | "excited" => "Говори на русском языке тепло, живо и радостно.",
            "sad" => "Говори на русском языке мягко, спокойно и с лёгкой грустью.",
            "angry" => "Говори на русском языке строго и выразительно.",
            "whisper" => "Говори на русском языке очень тихо, мягким шёпотом.",
            _ => "Говори на русском языке естественно, живо и дружелюбно.",
        };

        let tts_base = if self.base_url.contains("openrouter.ai")
            || matches!(self.provider, AiProvider::OpenAiCompat)
        {
            self.base_url.clone()
        } else {
            OPENROUTER_BASE_URL.to_string()
        };
        let url = format!("{}/audio/speech", tts_base.trim_end_matches('/'));
        let auth = self.auth_header();
        let headers = [
            ("Authorization", auth.as_str()),
            ("Content-Type", "application/json"),
            ("HTTP-Referer", "https://atrios.local"),
            ("X-Title", "AtriOS Station"),
        ];

        // Try wav first (direct aplay), then mp3 (decoded by atri-mp3dec)
        let mut last_err = String::new();
        for fmt in ["wav", "mp3"] {
            let mut fields = vec![
                ("model", Json::Str(self.tts_model.clone())),
                ("input", Json::Str(styled_input.clone())),
                ("voice", Json::Str(self.tts_voice.clone())),
                ("response_format", Json::Str(fmt.into())),
            ];
            if model_lower.contains("gpt-4o-mini-tts") {
                fields.push(("instructions", Json::Str(instructions.into())));
            }
            let payload = obj(fields).to_string_compact();
            match https::request_bytes(
                &url,
                Some(payload.as_bytes()),
                &headers,
                self.ca_file.as_deref(),
                30,
                MAX_AUDIO_BYTES,
                Some(cancel),
            ) {
                Ok(bytes) if bytes.len() > 64 => return Ok(bytes),
                Ok(_) => last_err = format!("OpenRouter TTS ({fmt}) returned empty audio"),
                Err(e) => last_err = e,
            }
            if cancel() {
                break;
            }
        }
        Err(last_err)
    }

    fn synthesize_atri_legacy(
        &self,
        text: &str,
        emotion: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, String> {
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

pub fn extract_emotion_tag(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("[emotion:") {
        if let Some(end) = rest.find(']') {
            let emo = rest[..end].trim().to_lowercase();
            let clean = rest[end + 1..].trim().to_string();
            let valid_emo = match emo.as_str() {
                "happy" | "excited" => "happy",
                "sad" => "sad",
                "angry" => "angry",
                "whisper" => "whisper",
                _ => "neutral",
            };
            if !clean.is_empty() {
                return (clean, valid_emo.to_string());
            }
        }
    }
    (trimmed.to_string(), "neutral".to_string())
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
