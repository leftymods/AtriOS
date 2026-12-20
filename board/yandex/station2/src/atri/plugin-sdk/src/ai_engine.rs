//! Provider-agnostic AI dialogue engine ported from Olegu621/OPENSTATION
//! (OpenAI-compatible / DeepSeek / GLM / Qwen / OpenRouter / Ollama — NO Gemini dependency):
//! - `AiErrorKind` & HTTP status classification
//! - `LiveEventKind` & `ToolCall` provider-neutral event types
//! - `ConversationContext`: bounded RAM-only sliding dialogue memory (30 turns / 24 KB)
//!   with inert tool execution receipts attached to the exact user turn
//! - `cloud_chat_endpoint`: validated endpoints for non-Gemini providers

use serde_json::{json, Value};
use std::collections::VecDeque;

// ---------------------------------------------------------------------------
// 1. Provider-neutral error & event model (from live_event.hpp)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiErrorKind {
    None,
    GeoBlocked,
    Auth,
    Quota,
    RateLimit,
    SessionExpired,
    InvalidRequest,
    Server,
    Transport,
}

impl AiErrorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::GeoBlocked => "geo_blocked",
            Self::Auth => "auth",
            Self::Quota => "quota",
            Self::RateLimit => "rate_limit",
            Self::SessionExpired => "session_expired",
            Self::InvalidRequest => "invalid_request",
            Self::Server => "server",
            Self::Transport => "transport",
        }
    }

    pub fn from_http_status(status: u16) -> Self {
        match status {
            200..=299 => Self::None,
            400 => Self::InvalidRequest,
            401 => Self::Auth,
            402 => Self::Quota,
            403 => Self::GeoBlocked,
            429 => Self::RateLimit,
            500..=599 => Self::Server,
            _ => Self::Transport,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveEventKind {
    Ready,
    UserTextDelta,
    ModelTurnBegin,
    ModelTextDelta,
    ModelAudio,
    TurnDone,
    TurnDropped,
    ToolCalls,
    Interrupted,
    GoingAway,
    Error,
    Closed,
}

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Value,
}

// ---------------------------------------------------------------------------
// 2. Non-Gemini OpenAI-compatible provider registry (from cloud_chat.hpp)
// ---------------------------------------------------------------------------

pub fn cloud_chat_endpoint(provider: &str, workspace: &str) -> Option<String> {
    match provider {
        "openai" => Some("https://api.openai.com/v1/chat/completions".to_string()),
        "deepseek" => Some("https://api.deepseek.com/chat/completions".to_string()),
        "glm" => Some("https://api.z.ai/api/paas/v4/chat/completions".to_string()),
        "openrouter" => Some("https://openrouter.ai/api/v1/chat/completions".to_string()),
        "groq" => Some("https://api.groq.com/openai/v1/chat/completions".to_string()),
        "qwen" => {
            let dot = workspace.find('.')?;
            if dot == 0 || dot > 63 {
                return None;
            }
            let label = &workspace[..dot];
            if label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return None;
            }
            let region = &workspace[dot + 1..];
            if !matches!(
                region,
                "ap-southeast-1" | "cn-beijing" | "cn-hongkong" | "us-east-1" | "ap-northeast-1"
            ) {
                return None;
            }
            Some(format!(
                "https://{workspace}.maas.aliyuncs.com/compatible-mode/v1/chat/completions"
            ))
        }
        _ => None,
    }
}

pub fn valid_api_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 512 && key.bytes().all(|b| (33..=126).contains(&b))
}

// ---------------------------------------------------------------------------
// 3. Bounded RAM-only ConversationContext with inert tool receipts
//    (from conversation_context.hpp)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ConversationTurn {
    pub id: u64,
    pub role: String, // "user" | "assistant"
    pub text: String,
    pub receipts: Vec<String>,
}

pub struct ConversationContext {
    turns: VecDeque<ConversationTurn>,
    total_bytes: usize,
    next_id: u64,
}

impl Default for ConversationContext {
    fn default() -> Self {
        Self::new()
    }
}

impl ConversationContext {
    pub const MAX_TURNS: usize = 30;
    pub const MAX_BYTES: usize = 24_000;
    pub const MAX_TURN_BYTES: usize = 8_000;

    pub fn new() -> Self {
        Self {
            turns: VecDeque::with_capacity(Self::MAX_TURNS),
            total_bytes: 0,
            next_id: 0,
        }
    }

    pub fn clear(&mut self) {
        self.turns.clear();
        self.total_bytes = 0;
    }

    pub fn len(&self) -> usize {
        self.turns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    /// Truncate on a UTF-8 char boundary if longer than `MAX_TURN_BYTES`.
    fn clamp_text(mut text: String) -> String {
        if text.len() > Self::MAX_TURN_BYTES {
            let mut end = Self::MAX_TURN_BYTES;
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push_str(" [текст сокращён]");
        }
        text
    }

    pub fn append(&mut self, role: &str, text: &str) -> u64 {
        let norm_role = match role {
            "user" => "user",
            "model" | "assistant" => "assistant",
            _ => return 0,
        };
        if text.is_empty() {
            return 0;
        }
        let clamped = Self::clamp_text(text.to_string());
        self.total_bytes += clamped.len();
        self.next_id += 1;
        let id = self.next_id;
        self.turns.push_back(ConversationTurn {
            id,
            role: norm_role.to_string(),
            text: clamped,
            receipts: Vec::new(),
        });
        self.prune();
        id
    }

    /// Build a safe inert receipt string for a completed tool call (no raw secrets/args).
    pub fn format_tool_receipt(name: &str, ok: bool, detail: Option<&Value>) -> String {
        let mut receipt = json!({
            "инструмент": name,
            "результат": if ok { "выполнено" } else { "ошибка" },
        });
        if let Some(vol) = detail.and_then(|d| d.get("volumePercent")).and_then(Value::as_i64) {
            if (0..=100).contains(&vol) {
                receipt["громкостьПроцентов"] = json!(vol);
            }
        }
        receipt.to_string()
    }

    pub fn attach_receipt(&mut self, turn_id: u64, name: &str, ok: bool, detail: Option<&Value>) {
        let line = Self::format_tool_receipt(name, ok, detail);
        if let Some(turn) = self.turns.iter_mut().rev().find(|t| t.id == turn_id) {
            self.total_bytes += line.len();
            turn.receipts.push(line);
            self.prune();
        }
    }

    /// Render recent history as OpenAI-compatible `messages` JSON array items.
    pub fn to_prompt_context(&self, max_turns: usize) -> String {
        let start = self.turns.len().saturating_sub(max_turns);
        let mut out = String::new();
        for turn in self.turns.iter().skip(start) {
            let who = if turn.role == "user" {
                "Пользователь"
            } else {
                "Атри"
            };
            out.push_str(who);
            out.push_str(": ");
            out.push_str(&turn.text);
            out.push('\n');
            for r in &turn.receipts {
                out.push_str("[действие] ");
                out.push_str(r);
                out.push('\n');
            }
        }
        out
    }

    fn prune(&mut self) {
        while self.turns.len() > Self::MAX_TURNS
            || (self.total_bytes > Self::MAX_BYTES && self.turns.len() > 2)
        {
            if let Some(old) = self.turns.pop_front() {
                let r_bytes: usize = old.receipts.iter().map(|s| s.len()).sum();
                self.total_bytes = self.total_bytes.saturating_sub(old.text.len() + r_bytes);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_kind_maps_http_statuses() {
        assert_eq!(AiErrorKind::from_http_status(200), AiErrorKind::None);
        assert_eq!(AiErrorKind::from_http_status(400), AiErrorKind::InvalidRequest);
        assert_eq!(AiErrorKind::from_http_status(401), AiErrorKind::Auth);
        assert_eq!(AiErrorKind::from_http_status(402), AiErrorKind::Quota);
        assert_eq!(AiErrorKind::from_http_status(403), AiErrorKind::GeoBlocked);
        assert_eq!(AiErrorKind::from_http_status(429), AiErrorKind::RateLimit);
        assert_eq!(AiErrorKind::from_http_status(503), AiErrorKind::Server);
    }

    #[test]
    fn cloud_chat_endpoints_exclude_gemini_and_validate_qwen() {
        assert!(cloud_chat_endpoint("gemini", "").is_none());
        assert_eq!(
            cloud_chat_endpoint("deepseek", "").as_deref(),
            Some("https://api.deepseek.com/chat/completions")
        );
        assert_eq!(
            cloud_chat_endpoint("openrouter", "").as_deref(),
            Some("https://openrouter.ai/api/v1/chat/completions")
        );
        assert!(cloud_chat_endpoint("qwen", "my-ws.ap-southeast-1").is_some());
        assert!(cloud_chat_endpoint("qwen", "bad_ws.us-west-1").is_none());
    }

    #[test]
    fn conversation_context_tracks_turns_and_tool_receipts() {
        let mut ctx = ConversationContext::new();
        let u1 = ctx.append("user", "Поставь громкость 60");
        ctx.attach_receipt(u1, "set_volume", true, Some(&json!({"volumePercent": 60})));
        ctx.append("assistant", "Готово, 60 процентов.");
        let rendered = ctx.to_prompt_context(6);
        assert!(rendered.contains("Пользователь: Поставь громкость 60"));
        assert!(rendered.contains("\"громкостьПроцентов\":60"));
        assert!(rendered.contains("Атри: Готово, 60 процентов."));
    }

    #[test]
    fn conversation_context_enforces_turn_limit() {
        let mut ctx = ConversationContext::new();
        for i in 0..40 {
            ctx.append("user", &format!("msg {i}"));
        }
        assert_eq!(ctx.len(), ConversationContext::MAX_TURNS);
    }
}
