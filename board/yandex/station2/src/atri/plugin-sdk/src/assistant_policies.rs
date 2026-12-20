//! OpenStation assistant voice policies ported to Rust.
//!
//! Covers:
//! - `wake_interrupt_policy`: wake/stop actions, cooldown, playback echo window.
//! - `wake_recovery_policy`: strict wake-prefix matching for ASR recovery.
//! - `command_transcript_gate`: holds speculative output until transcript settles.
//! - `short_music_command`: strict Russian short music controls (rejects qualifiers/quotes).
//! - `listening_deadline`: adaptive dialogue listening window.
//! - `voice_stop_policy`: disambiguates stopping assistant vs pausing music.
//! - `dictation_policy`: end-of-utterance, level meter, text cleanup, session ID validation.

use std::collections::VecDeque;

// ---------------------------------------------------------------------------
// 1. Wake Interrupt Policy (`assistant/wake_interrupt_policy.hpp`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeKeywordAction {
    Ignore,
    Start,
    Interrupt,
    Stop,
}

pub fn pause_wake_for_session_start(from_name: bool, commands_enabled: bool) -> bool {
    !from_name || !commands_enabled
}

pub fn allow_voice_reply_tail(
    idle: bool,
    playback: bool,
    commands_enabled: bool,
    cancelled: bool,
) -> bool {
    idle && playback && commands_enabled && !cancelled
}

pub fn wake_keyword_action(
    stop_word: bool,
    wake_enabled: bool,
    interrupt_enabled: bool,
    idle: bool,
    reply_pending: bool,
) -> WakeKeywordAction {
    if stop_word {
        return if (!idle || reply_pending) && interrupt_enabled {
            WakeKeywordAction::Stop
        } else {
            WakeKeywordAction::Ignore
        };
    }
    if !wake_enabled {
        return WakeKeywordAction::Ignore;
    }
    if reply_pending {
        return if interrupt_enabled {
            WakeKeywordAction::Interrupt
        } else {
            WakeKeywordAction::Ignore
        };
    }
    if idle {
        WakeKeywordAction::Start
    } else {
        WakeKeywordAction::Ignore
    }
}

pub fn is_voice_stop_keyword(keyword: &str) -> bool {
    let k = normalize_ru_lower(keyword);
    matches!(k.as_str(), "стоп" | "замолчи" | "хватит")
}

#[derive(Debug, Clone)]
pub struct WakeKeywordCooldown {
    pub name_ms: i64,
    pub stop_ms: i64,
    pub cooldown_ms: i64,
}

impl Default for WakeKeywordCooldown {
    fn default() -> Self {
        Self {
            name_ms: -10_000,
            stop_ms: -10_000,
            cooldown_ms: 1_500,
        }
    }
}

impl WakeKeywordCooldown {
    pub fn accept(&mut self, keyword: &str, now_ms: i64) -> bool {
        let last = if is_voice_stop_keyword(keyword) {
            &mut self.stop_ms
        } else {
            &mut self.name_ms
        };
        if now_ms - *last < self.cooldown_ms {
            return false;
        }
        *last = now_ms;
        true
    }
}

#[derive(Debug, Default, Clone)]
pub struct WakePlaybackKeywords {
    recent: Vec<(String, i64)>,
}

impl WakePlaybackKeywords {
    pub const ECHO_WINDOW_MS: i64 = 1_500;

    pub fn clear(&mut self) {
        self.recent.clear();
    }

    pub fn prune(&mut self, now_ms: i64) {
        self.recent
            .retain(|(_, ts)| now_ms - *ts <= Self::ECHO_WINDOW_MS);
    }

    pub fn record(&mut self, keyword: &str, now_ms: i64) {
        self.prune(now_ms);
        if let Some(entry) = self.recent.iter_mut().find(|(k, _)| k == keyword) {
            entry.1 = now_ms;
            return;
        }
        self.recent.push((keyword.to_string(), now_ms));
    }

    pub fn contains(&mut self, keyword: &str, now_ms: i64) -> bool {
        self.prune(now_ms);
        self.recent
            .iter()
            .any(|(k, ts)| k == keyword && *ts - now_ms <= Self::ECHO_WINDOW_MS)
    }
}

// ---------------------------------------------------------------------------
// 2. Wake Recovery Prefix (`assistant/wake_recovery_policy.hpp`)
// ---------------------------------------------------------------------------

pub fn normalize_ru_lower(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        let mapped = match ch {
            'A'..='Z' => (ch as u8 - b'A' + b'a') as char,
            '\u{0401}' | '\u{0451}' => 'е', // Ё/ё -> е
            '\u{0410}'..='\u{042F}' => char::from_u32(ch as u32 + 0x20).unwrap_or(ch),
            _ => ch,
        };
        if mapped.is_alphanumeric() {
            out.push(mapped);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Returns the matching wake prefix only if it appears at the exact start of `transcript`.
pub fn recovery_wake_prefix<'a>(transcript: &str, wake_names: &'a [&str]) -> Option<&'a str> {
    let norm = normalize_ru_lower(transcript);
    for &name in wake_names {
        let n = normalize_ru_lower(name);
        if n.is_empty() {
            continue;
        }
        if norm == n || norm.starts_with(&format!("{n} ")) {
            return Some(name);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 3. Command Transcript Gate (`assistant/command_transcript_gate.hpp`)
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
pub struct CommandTranscriptGate {
    pub text: String,
    pub resolved: bool,
    pub is_final: bool,
    pub last_input_ms: i64,
    pub first_output_ms: i64,
    pub bytes: usize,
    pub held: VecDeque<Vec<u8>>,
}

impl CommandTranscriptGate {
    pub const MAX_BYTES: usize = 8 * 1024 * 1024;
    pub const MAX_HELD: usize = 1024;

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn input(&mut self, text: &str, is_final: bool, finished: bool, now_ms: i64) {
        if is_final {
            self.text = text.to_string();
        } else {
            self.text.push_str(text);
        }
        self.is_final = is_final || finished;
        self.last_input_ms = now_ms;
    }

    pub fn stash(&mut self, payload: Vec<u8>, now_ms: i64) -> bool {
        if self.first_output_ms == 0 {
            self.first_output_ms = now_ms;
        }
        self.bytes += payload.len() + 128;
        if self.bytes > Self::MAX_BYTES || self.held.len() >= Self::MAX_HELD {
            return false;
        }
        self.held.push_back(payload);
        true
    }

    pub fn ready(&self, streaming_final_provider: bool, now_ms: i64) -> bool {
        self.is_final
            || (!streaming_final_provider
                && self.first_output_ms != 0
                && !self.text.is_empty()
                && now_ms - self.last_input_ms >= 500)
    }

    pub fn release_due(&self, streaming_final_provider: bool, playback: bool, now_ms: i64) -> bool {
        if self.ready(streaming_final_provider, now_ms) {
            return true;
        }
        let budget = if !streaming_final_provider && !playback && self.text.is_empty() {
            450
        } else {
            950
        };
        self.first_output_ms != 0 && now_ms - self.first_output_ms >= budget
    }

    pub fn expired(&self, now_ms: i64) -> bool {
        self.first_output_ms != 0 && now_ms - self.first_output_ms >= 4_000
    }
}

// ---------------------------------------------------------------------------
// 4. Short Music Command (`assistant/short_music_command.hpp`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortMusicCommand {
    None,
    Next,
    Pause,
    Resume,
    Stop,
}

pub fn has_short_command_qualifier(raw: &str) -> bool {
    raw.chars()
        .any(|c| c.is_ascii_digit() || matches!(c, '%' | '"' | '«' | '“'))
}

pub fn short_music_command(raw: &str, wake_names: &[&str]) -> ShortMusicCommand {
    if has_short_command_qualifier(raw) {
        return ShortMusicCommand::None;
    }
    let mut text = normalize_ru_lower(raw);
    if let Some(prefix) = recovery_wake_prefix(&text, wake_names) {
        let p = normalize_ru_lower(prefix);
        text = if text.len() == p.len() {
            String::new()
        } else {
            text[p.len() + 1..].to_string()
        };
    }
    if let Some(rest) = text.strip_prefix("пожалуйста ") {
        text = rest.to_string();
    }
    if let Some(rest) = text.strip_suffix(" пожалуйста") {
        text = rest.to_string();
    }
    match text.as_str() {
        "останови музыку" | "выключи музыку" | "останови воспроизведение" | "стоп" => {
            ShortMusicCommand::Stop
        }
        "включи следующий трек"
        | "включи следующую песню"
        | "следующая композиция"
        | "пропусти трек"
        | "дальше"
        | "следующая"
        | "следующее"
        | "следующий"
        | "следующая песня"
        | "следующий трек" => ShortMusicCommand::Next,
        "поставь музыку на паузу"
        | "музыку на паузу"
        | "поставь на паузу музыку"
        | "приостанови музыку"
        | "пауза"
        | "на паузу"
        | "поставь на паузу" => ShortMusicCommand::Pause,
        "продолжи музыку"
        | "возобнови музыку"
        | "продолжить воспроизведение"
        | "сними музыку с паузы"
        | "продолжить"
        | "продолжи"
        | "продолжай" => ShortMusicCommand::Resume,
        _ => ShortMusicCommand::None,
    }
}

// ---------------------------------------------------------------------------
// 5. Listening Deadline (`assistant/listening_deadline.hpp`)
// ---------------------------------------------------------------------------

pub fn listening_deadline_ms(
    now_ms: i64,
    base_window_ms: i64,
    max_window_ms: i64,
    speech_active: bool,
) -> i64 {
    let ext = if speech_active {
        max_window_ms.max(base_window_ms)
    } else {
        base_window_ms.max(500)
    };
    now_ms + ext
}

// ---------------------------------------------------------------------------
// 6. Voice Stop Policy (`assistant/voice_stop_policy.hpp`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceStopTarget {
    Ignore,
    Assistant,
    Music,
}

#[allow(clippy::too_many_arguments)]
pub fn voice_stop_target(
    bare_stop: bool,
    reply_pending: bool,
    voice_playback: bool,
    session_active: bool,
    initial_wake_command: bool,
    name_interrupted_reply: bool,
    interrupt_enabled: bool,
    music_enabled: bool,
    music_playing: bool,
) -> VoiceStopTarget {
    if ((reply_pending || voice_playback) && !initial_wake_command)
        || (session_active && name_interrupted_reply)
    {
        return if interrupt_enabled {
            VoiceStopTarget::Assistant
        } else {
            VoiceStopTarget::Ignore
        };
    }
    if bare_stop && music_enabled {
        return VoiceStopTarget::Music;
    }
    if bare_stop && initial_wake_command && music_playing {
        return VoiceStopTarget::Ignore;
    }
    if session_active && interrupt_enabled {
        return VoiceStopTarget::Assistant;
    }
    VoiceStopTarget::Ignore
}

// ---------------------------------------------------------------------------
// 7. Dictation Policy (`assistant/dictation_policy.hpp`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct DictationTiming {
    pub max_wait_for_speech_sec: f64,
    pub silence_after_text_sec: f64,
    pub stable_text_sec: f64,
    pub max_session_sec: f64,
}

impl Default for DictationTiming {
    fn default() -> Self {
        Self {
            max_wait_for_speech_sec: 7.0,
            silence_after_text_sec: 1.8,
            stable_text_sec: 4.0,
            max_session_sec: 30.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationEnd {
    None,
    NoSpeech,
    Silence,
    MaxLength,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DictationProgress {
    pub elapsed_sec: f64,
    pub since_text_change_sec: f64,
    pub since_voice_sec: f64,
    pub has_text: bool,
}

pub fn dictation_should_end(p: DictationProgress, t: DictationTiming) -> DictationEnd {
    if p.elapsed_sec >= t.max_session_sec {
        return DictationEnd::MaxLength;
    }
    if !p.has_text {
        if p.elapsed_sec >= t.max_wait_for_speech_sec && p.since_voice_sec >= 1.0 {
            return DictationEnd::NoSpeech;
        }
        if p.elapsed_sec >= t.max_wait_for_speech_sec + 3.0 {
            return DictationEnd::NoSpeech;
        }
        return DictationEnd::None;
    }
    if p.since_text_change_sec >= t.silence_after_text_sec
        && p.since_voice_sec >= t.silence_after_text_sec * 0.6
    {
        return DictationEnd::Silence;
    }
    if p.since_text_change_sec >= t.stable_text_sec {
        return DictationEnd::Silence;
    }
    DictationEnd::None
}

pub fn dictation_end_reason(e: DictationEnd) -> &'static str {
    match e {
        DictationEnd::NoSpeech => "no_speech",
        DictationEnd::Silence => "silence",
        DictationEnd::MaxLength => "max_length",
        DictationEnd::None => "",
    }
}

pub fn dictation_level(rms: f32, noise_rms: f32) -> f32 {
    let floor = noise_rms.max(40.0);
    let db = 20.0 * (rms.max(1.0) / floor).log10();
    ((db - 3.0) / 24.0).clamp(0.0, 1.0)
}

pub fn dictation_clean_text(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn dictation_session_id_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 48
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_interrupt_and_stop_target() {
        assert_eq!(
            wake_keyword_action(true, true, true, false, true),
            WakeKeywordAction::Stop
        );
        assert_eq!(
            wake_keyword_action(false, true, true, false, true),
            WakeKeywordAction::Interrupt
        );
        assert_eq!(
            voice_stop_target(true, false, false, false, false, false, true, true, true),
            VoiceStopTarget::Music
        );
        assert_eq!(
            voice_stop_target(true, true, false, true, false, false, true, true, true),
            VoiceStopTarget::Assistant
        );
    }

    #[test]
    fn short_music_command_parses_russian_and_blocks_quotes() {
        assert_eq!(
            short_music_command("Атри, поставь на паузу пожалуйста", &["атри"]),
            ShortMusicCommand::Pause
        );
        assert_eq!(
            short_music_command("следующий трек", &["атри"]),
            ShortMusicCommand::Next
        );
        assert_eq!(
            short_music_command("включи \"стоп\"", &["атри"]),
            ShortMusicCommand::None
        );
    }

    #[test]
    fn transcript_gate_and_dictation() {
        let mut g = CommandTranscriptGate::default();
        g.input("пауз", false, false, 100);
        assert!(g.stash(vec![1, 2, 3], 150));
        assert!(!g.ready(false, 500));
        assert!(g.ready(false, 650));

        assert_eq!(
            dictation_should_end(
                DictationProgress {
                    elapsed_sec: 31.0,
                    ..Default::default()
                },
                DictationTiming::default(),
            ),
            DictationEnd::MaxLength
        );
        assert_eq!(dictation_clean_text("  привет   мир \n "), "привет мир");
        assert!(dictation_session_id_ok("sess_01-abc"));
        assert!(!dictation_session_id_ok("bad id!"));
    }
}
