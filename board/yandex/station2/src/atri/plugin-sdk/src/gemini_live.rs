//! OpenStation Gemini Live API WebSocket event parser ported to Rust
//! (from `assistant/gemini_live_parser.hpp` / `.cpp`), plus `classify_gemini_close`
//! and compact IANA timezone offset lookup for offline schedules/clocks.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GeminiCloseKind {
    None,
    GeoBlocked,
    Quota,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GeminiEventKind {
    Error,
    Ready,
    GoingAway,
    ToolCalls,
    Interrupted,
    UserTextDelta,
    ModelTurnBegin,
    ModelAudio,
    ModelTextDelta,
    TurnDone,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeminiToolCall {
    pub id: String,
    pub name: String,
    pub args: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeminiLiveEvent {
    pub kind: GeminiEventKind,
    pub text: String,
    pub error_kind: GeminiCloseKind,
    pub user_text_finished: bool,
    pub audio_base64: String,
    pub audio_rate: u32,
    pub calls: Vec<GeminiToolCall>,
}

impl GeminiLiveEvent {
    fn simple(kind: GeminiEventKind) -> Self {
        Self {
            kind,
            text: String::new(),
            error_kind: GeminiCloseKind::None,
            user_text_finished: false,
            audio_base64: String::new(),
            audio_rate: 0,
            calls: Vec::new(),
        }
    }
}

fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    haystack.to_ascii_lowercase().contains(needle_lower)
}

fn classify_error_text(text: &str) -> GeminiCloseKind {
    if contains_ci(text, "location")
        || contains_ci(text, "region")
        || contains_ci(text, "country")
        || contains_ci(text, "unavailable")
    {
        return GeminiCloseKind::GeoBlocked;
    }
    if contains_ci(text, "quota") || contains_ci(text, "billing") || contains_ci(text, "plan") {
        return GeminiCloseKind::Quota;
    }
    GeminiCloseKind::None
}

/// Classifies a Gemini Live WebSocket close code and reason for retry/fallback routing.
pub fn classify_gemini_close(code: u16, reason: &str) -> GeminiCloseKind {
    if matches!(code, 1007 | 1006 | 0)
        || contains_ci(reason, "location")
        || contains_ci(reason, "region")
        || contains_ci(reason, "country")
    {
        return GeminiCloseKind::GeoBlocked;
    }
    if code == 1011
        || contains_ci(reason, "quota")
        || contains_ci(reason, "billing")
        || contains_ci(reason, "plan")
    {
        return GeminiCloseKind::Quota;
    }
    GeminiCloseKind::None
}

/// Parses `rate=<hz>` from PCM MIME types like `"audio/pcm;rate=24000"`.
pub fn parse_pcm_sample_rate(mime: &str) -> u32 {
    let lower = mime.to_ascii_lowercase();
    if !lower.starts_with("audio/pcm") {
        return 0;
    }
    if let Some(pos) = lower.find("rate=") {
        let digits: String = lower[pos + 5..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        return digits.parse::<u32>().unwrap_or(24_000);
    }
    24_000
}

fn parse_frame(raw: &str, cancelled: Option<&mut HashSet<String>>) -> Vec<GeminiLiveEvent> {
    let Ok(msg) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    if !msg.is_object() {
        return Vec::new();
    }
    let mut out = Vec::new();

    if let Some(err) = msg.get("error").and_then(Value::as_object) {
        let em = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Gemini API error");
        let mut ev = GeminiLiveEvent::simple(GeminiEventKind::Error);
        ev.text = em.to_string();
        ev.error_kind = classify_error_text(em);
        out.push(ev);
    }

    if msg.get("setupComplete").is_some() {
        out.push(GeminiLiveEvent::simple(GeminiEventKind::Ready));
    }

    if let Some(ga) = msg.get("goAway") {
        let mut ev = GeminiLiveEvent::simple(GeminiEventKind::GoingAway);
        if let Some(t) = ga.get("timeLeft").and_then(Value::as_str) {
            ev.text = t.to_string();
        }
        out.push(ev);
    }

    if let (Some(set), Some(ids)) = (
        cancelled,
        msg.get("toolCallCancellation")
            .and_then(|c| c.get("ids"))
            .and_then(Value::as_array),
    ) {
        for id in ids {
            if let Some(s) = id.as_str() {
                if !s.is_empty() {
                    set.insert(s.to_string());
                }
            }
        }
    }

    if let Some(fcalls) = msg
        .get("toolCall")
        .and_then(|t| t.get("functionCalls"))
        .and_then(Value::as_array)
    {
        let mut ev = GeminiLiveEvent::simple(GeminiEventKind::ToolCalls);
        for fc in fcalls {
            ev.calls.push(GeminiToolCall {
                id: fc
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                name: fc
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                args: fc
                    .get("args")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(serde_json::Map::new())),
            });
        }
        out.push(ev);
    }

    if let Some(sc) = msg.get("serverContent").and_then(Value::as_object) {
        if sc
            .get("interrupted")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            out.push(GeminiLiveEvent::simple(GeminiEventKind::Interrupted));
        }

        if let Some(it) = sc.get("inputTranscription").and_then(Value::as_object) {
            if let Some(delta) = it.get("text").and_then(Value::as_str) {
                let finished = it
                    .get("finished")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !delta.is_empty() || finished {
                    let mut ev = GeminiLiveEvent::simple(GeminiEventKind::UserTextDelta);
                    ev.text = delta.to_string();
                    ev.user_text_finished = finished;
                    out.push(ev);
                }
            }
        }

        if let Some(mt) = sc.get("modelTurn").and_then(Value::as_object) {
            out.push(GeminiLiveEvent::simple(GeminiEventKind::ModelTurnBegin));
            if let Some(parts) = mt.get("parts").and_then(Value::as_array) {
                for pt in parts {
                    if let Some(idata) = pt.get("inlineData").and_then(Value::as_object) {
                        let mime = idata
                            .get("mimeType")
                            .and_then(Value::as_str)
                            .unwrap_or("audio/pcm");
                        let b64 = idata.get("data").and_then(Value::as_str).unwrap_or("");
                        let rate = parse_pcm_sample_rate(mime);
                        if rate > 0 && !b64.is_empty() {
                            let mut ev = GeminiLiveEvent::simple(GeminiEventKind::ModelAudio);
                            ev.audio_base64 = b64.to_string();
                            ev.audio_rate = rate;
                            out.push(ev);
                        }
                    } else if let Some(txt) = pt.get("text").and_then(Value::as_str) {
                        let thought = pt.get("thought").and_then(Value::as_bool).unwrap_or(false);
                        if !thought && !txt.is_empty() {
                            let mut ev = GeminiLiveEvent::simple(GeminiEventKind::ModelTextDelta);
                            ev.text = txt.to_string();
                            out.push(ev);
                        }
                    }
                }
            }
        }

        if let Some(delta) = sc
            .get("outputTranscription")
            .and_then(|o| o.get("text"))
            .and_then(Value::as_str)
        {
            if !delta.is_empty() {
                let mut ev = GeminiLiveEvent::simple(GeminiEventKind::ModelTextDelta);
                ev.text = delta.to_string();
                out.push(ev);
            }
        }

        let turn_done = sc
            .get("turnComplete")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || sc
                .get("generationComplete")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        if turn_done {
            out.push(GeminiLiveEvent::simple(GeminiEventKind::TurnDone));
        }
    }

    out
}

pub fn parse_gemini_server_json(raw: &str) -> Vec<GeminiLiveEvent> {
    parse_frame(raw, None)
}

#[derive(Debug, Default)]
pub struct GeminiSessionEvents {
    seen_ids: HashSet<String>,
}

impl GeminiSessionEvents {
    pub fn parse(&mut self, raw: &str, held: &mut Vec<GeminiLiveEvent>) -> Vec<GeminiLiveEvent> {
        let mut cancelled = HashSet::new();
        let mut events = parse_frame(raw, Some(&mut cancelled));

        if !cancelled.is_empty() {
            for id in &cancelled {
                self.seen_ids.insert(id.clone());
            }
            for ev in held.iter_mut() {
                if ev.kind == GeminiEventKind::ToolCalls {
                    ev.calls.retain(|c| !cancelled.contains(&c.id));
                }
            }
            held.retain(|ev| ev.kind != GeminiEventKind::ToolCalls || !ev.calls.is_empty());
        }

        let interrupted = events
            .iter()
            .any(|ev| ev.kind == GeminiEventKind::Interrupted);
        for ev in events.iter_mut() {
            if ev.kind != GeminiEventKind::ToolCalls {
                continue;
            }
            ev.calls.retain(|c| {
                let dup = !c.id.is_empty() && !self.seen_ids.insert(c.id.clone());
                !dup && !interrupted
            });
        }
        events.retain(|ev| ev.kind != GeminiEventKind::ToolCalls || !ev.calls.is_empty());
        events
    }
}

/// Offline timezone UTC offset helper (minutes) for common regions.
pub fn offline_timezone_offset_minutes(tz: &str) -> Option<i32> {
    match tz.trim() {
        "UTC" | "Etc/UTC" | "GMT" => Some(0),
        "Europe/Kaliningrad" => Some(120),
        "Europe/Moscow" | "Europe/Minsk" | "Europe/Istanbul" => Some(180),
        "Europe/Samara" | "Asia/Yerevan" | "Asia/Baku" | "Asia/Tbilisi" | "Asia/Dubai" => Some(240),
        "Asia/Yekaterinburg" | "Asia/Almaty" | "Asia/Tashkent" => Some(300),
        "Asia/Omsk" => Some(360),
        "Asia/Novosibirsk" | "Asia/Krasnoyarsk" | "Asia/Bangkok" => Some(420),
        "Asia/Irkutsk" | "Asia/Shanghai" | "Asia/Singapore" => Some(480),
        "Asia/Yakutsk" | "Asia/Tokyo" | "Asia/Seoul" => Some(540),
        "Asia/Vladivostok" => Some(600),
        "Asia/Magadan" | "Asia/Sakhalin" => Some(660),
        "Asia/Kamchatka" => Some(720),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gemini_setup_audio_tool_and_dedup() {
        let mut sess = GeminiSessionEvents::default();
        let mut held = Vec::new();
        let setup = r#"{"setupComplete":{}}"#;
        assert_eq!(sess.parse(setup, &mut held)[0].kind, GeminiEventKind::Ready);

        let tool = r#"{"toolCall":{"functionCalls":[{"id":"c1","name":"set_light","args":{"on":true}}]}}"#;
        let evs = sess.parse(tool, &mut held);
        assert_eq!(evs[0].calls.len(), 1);
        assert_eq!(evs[0].calls[0].name, "set_light");
        // Duplicate call id is ignored
        assert!(sess.parse(tool, &mut held).is_empty());

        let content = r#"{"serverContent":{"modelTurn":{"parts":[{"inlineData":{"mimeType":"audio/pcm;rate=24000","data":"AAAA"}},{"text":"Привет"}]},"turnComplete":true}}"#;
        let evs2 = parse_gemini_server_json(content);
        assert_eq!(evs2[0].kind, GeminiEventKind::ModelTurnBegin);
        assert_eq!(evs2[1].kind, GeminiEventKind::ModelAudio);
        assert_eq!(evs2[1].audio_rate, 24_000);
        assert_eq!(evs2[2].kind, GeminiEventKind::ModelTextDelta);
        assert_eq!(evs2[3].kind, GeminiEventKind::TurnDone);
    }

    #[test]
    fn classifies_close_and_timezones() {
        assert_eq!(classify_gemini_close(1007, ""), GeminiCloseKind::GeoBlocked);
        assert_eq!(classify_gemini_close(1011, "quota"), GeminiCloseKind::Quota);
        assert_eq!(classify_gemini_close(1000, "ok"), GeminiCloseKind::None);
        assert_eq!(offline_timezone_offset_minutes("Europe/Moscow"), Some(180));
        assert_eq!(offline_timezone_offset_minutes("Asia/Vladivostok"), Some(600));
    }
}

// ---------------------------------------------------------------------------
// Gemini Live API WebSocket Setup Configuration
// ---------------------------------------------------------------------------

pub const GEMINI_LIVE_WS_BASE: &str =
    "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
pub const GEMINI_LIVE_DEFAULT_MODEL: &str =
    "models/gemini-2.5-flash-native-audio-preview-09-2025";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeminiLiveConfig {
    pub api_key: String,
    pub model: String,
    pub voice_name: String,
    pub system_prompt: String,
}

impl GeminiLiveConfig {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            model: GEMINI_LIVE_DEFAULT_MODEL.to_string(),
            voice_name: "Aoede".to_string(),
            system_prompt: "Ты — Атри, голосовой ассистент умной колонки. Отвечай кратко и по делу на русском.".to_string(),
        }
    }

    pub fn is_valid_api_key(&self) -> bool {
        let k = self.api_key.trim();
        k.len() >= 20 && k.bytes().all(|b| b.is_ascii_graphic())
    }

    pub fn ws_url(&self) -> Option<String> {
        if !self.is_valid_api_key() {
            return None;
        }
        Some(format!("{GEMINI_LIVE_WS_BASE}?key={}", self.api_key.trim()))
    }

    pub fn setup_frame_json(&self) -> serde_json::Value {
        serde_json::json!({
            "setup": {
                "model": self.model,
                "generationConfig": {
                    "responseModalities": ["AUDIO"],
                    "speechConfig": {
                        "voiceConfig": {
                            "prebuiltVoiceConfig": {
                                "voiceName": self.voice_name
                            }
                        }
                    }
                },
                "inputAudioTranscription": {},
                "outputAudioTranscription": {},
                "systemInstruction": {
                    "parts": [{ "text": self.system_prompt }]
                }
            }
        })
    }
}

// ---------------------------------------------------------------------------
// Full OpenStation Gemini Live Protocol Helpers (Tools, Grounding, Audio, Retry)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GeminiRetryAction {
    ReconnectBackoff,
    TryAlternateRoute,
    DisableGoogleSearchAndRetry,
}

/// Mirrors OpenStation's retry policy for Gemini Live close codes and error kinds.
pub fn next_gemini_retry_action(close_kind: GeminiCloseKind, google_search_enabled: bool) -> GeminiRetryAction {
    match close_kind {
        GeminiCloseKind::GeoBlocked => GeminiRetryAction::TryAlternateRoute,
        GeminiCloseKind::Quota if google_search_enabled => {
            GeminiRetryAction::DisableGoogleSearchAndRetry
        }
        GeminiCloseKind::Quota | GeminiCloseKind::None => GeminiRetryAction::ReconnectBackoff,
    }
}

/// Builds the `tools` array for Gemini Live `setup`, including speaker controls
/// and optional `googleSearch` grounding (disabled automatically on Quota errors).
pub fn gemini_tools_declaration_json(enable_google_search: bool) -> Value {
    let mut tools = vec![serde_json::json!({
        "functionDeclarations": [
            {
                "name": "set_volume",
                "description": "Set speaker volume percentage (5..100)",
                "parameters": {
                    "type": "OBJECT",
                    "properties": { "percent": { "type": "INTEGER" } },
                    "required": ["percent"]
                }
            },
            {
                "name": "adjust_volume",
                "description": "Change speaker volume by relative delta (-50..50)",
                "parameters": {
                    "type": "OBJECT",
                    "properties": { "delta": { "type": "INTEGER" } },
                    "required": ["delta"]
                }
            },
            { "name": "ymusic_wave", "description": "Start Yandex Music My Wave" },
            { "name": "ymusic_likes", "description": "Play liked tracks in Yandex Music" },
            { "name": "music_pause", "description": "Pause active music playback" },
            { "name": "music_resume", "description": "Resume music playback" },
            { "name": "music_next", "description": "Skip to next track" },
            {
                "name": "smart_home_command",
                "description": "Control Zigbee or Home Assistant device",
                "parameters": {
                    "type": "OBJECT",
                    "properties": {
                        "target": { "type": "STRING" },
                        "action": { "type": "STRING" }
                    },
                    "required": ["target", "action"]
                }
            }
        ]
    })];
    if enable_google_search {
        tools.push(serde_json::json!({ "googleSearch": {} }));
    }
    Value::Array(tools)
}

/// Builds a `realtimeInput` frame streaming 16 kHz PCM16 mic audio (base64).
pub fn gemini_realtime_audio_frame(pcm_16k_base64: &str) -> Value {
    serde_json::json!({
        "realtimeInput": {
            "mediaChunks": [{
                "mimeType": "audio/pcm;rate=16000",
                "data": pcm_16k_base64
            }]
        }
    })
}

/// Builds a `toolResponse` frame returning tool execution results to Gemini Live.
pub fn gemini_tool_response_frame(call_id: &str, name: &str, result: Value) -> Value {
    serde_json::json!({
        "toolResponse": {
            "functionResponses": [{
                "id": call_id,
                "name": name,
                "response": result
            }]
        }
    })
}

/// Builds a `clientContent` text turn frame.
pub fn gemini_text_turn_frame(text: &str) -> Value {
    serde_json::json!({
        "clientContent": {
            "turns": [{
                "role": "user",
                "parts": [{ "text": text }]
            }],
            "turnComplete": true
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundingSource {
    pub title: String,
    pub uri: String,
}

/// Extracts web grounding citations from Gemini `candidates[].groundingMetadata.groundingChunks`.
pub fn parse_gemini_grounding_sources(resp: &Value) -> Vec<GroundingSource> {
    let mut out = Vec::new();
    let Some(cands) = resp.get("candidates").and_then(Value::as_array) else {
        return out;
    };
    for c in cands {
        let Some(chunks) = c
            .get("groundingMetadata")
            .and_then(|g| g.get("groundingChunks"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for ch in chunks {
            if let Some(web) = ch.get("web").and_then(Value::as_object) {
                let uri = web.get("uri").and_then(Value::as_str).unwrap_or("").trim();
                let title = web
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or(uri)
                    .trim();
                if !uri.is_empty() && (uri.starts_with("https://") || uri.starts_with("http://")) {
                    out.push(GroundingSource {
                        title: title.to_string(),
                        uri: uri.to_string(),
                    });
                }
            }
        }
    }
    out
}

/// Builds a compact Google Search grounding request payload for Gemini REST `generateContent`.
pub fn gemini_grounded_rest_body(query: &str, system_prompt: &str) -> Value {
    serde_json::json!({
        "systemInstruction": {
            "parts": [{ "text": system_prompt }]
        },
        "contents": [{
            "role": "user",
            "parts": [{ "text": query }]
        }],
        "tools": [{ "googleSearch": {} }]
    })
}
