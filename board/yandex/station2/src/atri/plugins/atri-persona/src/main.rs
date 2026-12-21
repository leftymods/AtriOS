use atri_ai_client::{extract_mcp_tools, AiClient};
use atri_plugin_sdk::ai_engine::ConversationContext;
use atri_plugin_sdk::{
    bus_channel, run_service_plugin, BusSender, AtriMessage, AtriPlugin, MSG_PERSONA_QUERY,
    MSG_PLUGIN_ERROR, MSG_SPEAK, MSG_STOP, MSG_UTTERANCE,
};
use std::sync::Mutex;
use serde_json::{json, Value};
use std::os::unix::net::UnixDatagram;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tracing::{error, info, warn};

const ALARMS_FILE: &str = "/var/lib/atrios/alarms.json";

fn spawn_reaped(program: &str, args: &[&str]) {
    if let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

fn set_volume_pct(pct: i32) {
    let clamped = pct.clamp(5, 100).to_string();
    spawn_reaped("/usr/lib/atrios/audio", &["volume", &clamped]);
}

fn adjust_volume_delta(delta: i32) {
    let cur = std::fs::read_to_string("/var/lib/atrios/volume")
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(50);
    set_volume_pct(cur + delta.clamp(-50, 50));
}

fn run_ymusic(args: &[&str]) {
    spawn_reaped("/usr/lib/atrios/ymusic", args);
}

fn save_alarm(hour: i64, minute: i64) {
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
        return;
    }
    let mut alarms: Vec<Value> = std::fs::read_to_string(ALARMS_FILE)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
        .unwrap_or_default();
    alarms.retain(|a| {
        !(a.get("hour").and_then(Value::as_i64) == Some(hour)
            && a.get("minute").and_then(Value::as_i64) == Some(minute))
    });
    let next_id = alarms
        .iter()
        .filter_map(|a| a.get("id").and_then(Value::as_i64))
        .max()
        .unwrap_or(0)
        + 1;
    alarms.push(json!({
        "id": next_id,
        "hour": hour,
        "minute": minute,
        "enabled": true,
    }));
    if let Ok(serialized) = serde_json::to_string_pretty(&alarms) {
        let _ = std::fs::write(ALARMS_FILE, serialized);
    }
}

fn cancel_all_alarms() {
    let _ = std::fs::write(ALARMS_FILE, "[]\n");
}

fn start_timer(secs: u64, tx: BusSender) {
    let clamped = secs.clamp(1, 12 * 3600);
    let secs_str = clamped.to_string();
    let _ = Command::new("/usr/lib/atrios/light")
        .args(["screen", "timer_set", &secs_str])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(clamped));
        let _ = Command::new("/usr/lib/atrios/light")
            .args(["screen", "timer_off"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let sound_id = std::fs::read_to_string("/var/lib/atrios/alert_sounds.json")
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.get("timer").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| "crystal_pulse".into());
        let wav_path = format!("/usr/share/atrios/sounds/{sound_id}.wav");
        if std::path::Path::new(&wav_path).is_file() {
            let _ = Command::new("/usr/bin/aplay")
                .args(["-q", "-D", "default", &wav_path])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = tx.emit(AtriMessage::new(
            MSG_SPEAK,
            json!({
                "utterance": "Таймер завершён!",
                "lang": "ru-ru",
                "whisper": false,
                "emotion": "happy",
                "source": "atri-persona-timer",
            }),
        ));
    });
}

fn control_bluetooth(enable: bool) {
    std::thread::spawn(move || {
        if !enable {
            if let Ok(sock) = UnixDatagram::unbound() {
                let _ = sock.send_to(b"pause", "/var/run/atrios/bt_cmd.sock");
            }
        }
        let action = if enable { "on" } else { "off" };
        let ok = Command::new("/usr/lib/atrios/wireless")
            .args(["bt", "speaker", action])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if enable && ok {
            let _ = Command::new("/usr/lib/atrios/wireless")
                .args(["bt", "pair", "120"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        } else if !enable && ok {
            let _ = Command::new("/usr/lib/atrios/wireless")
                .args(["bt", "hide"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    });
}

fn execute_mcp_tool(name: &str, args: &str, tx: &BusSender) {
    info!(tool = name, args, "atri-persona: executing MCP speaker tool");
    match name {
        "set_volume" => {
            if let Ok(v) = args.trim().trim_end_matches('%').parse::<i32>() {
                set_volume_pct(v);
            }
        }
        "adjust_volume" => {
            if let Ok(d) = args.trim().trim_end_matches('%').parse::<i32>() {
                adjust_volume_delta(d);
            }
        }
        "ymusic_wave" => run_ymusic(&["wave"]),
        "ymusic_station" => {
            let st = args.trim();
            if !st.is_empty() && st.len() <= 64 {
                run_ymusic(&["station", st]);
            }
        }
        "ymusic_likes" => run_ymusic(&["likes"]),
        "ymusic_search" => {
            let q = args.trim();
            if !q.is_empty() && q.len() <= 160 {
                run_ymusic(&["search", q]);
            }
        }
        "ymusic_control" => {
            let act = args.trim().to_ascii_lowercase();
            if matches!(
                act.as_str(),
                "play" | "pause" | "toggle" | "next" | "prev" | "like" | "dislike" | "repeat" | "stop" | "now"
            ) {
                run_ymusic(&[act.as_str()]);
            }
        }
        "play_radio" => {
            let q = args.trim();
            let phrase = if q.is_empty() {
                "включи радио".to_string()
            } else {
                format!("включи интернет радио {q}")
            };
            let _ = tx.emit(AtriMessage::new(
                MSG_UTTERANCE,
                json!({"utterances": [phrase], "lang": "ru-ru"}),
            ));
        }
        "cancel_timer" => {
            let _ = std::fs::remove_file("/var/run/atrios/timers.json");
            let _ = std::fs::remove_file("/var/run/atrios/timer_display.json");
            spawn_reaped("/usr/lib/atrios/light", &["screen", "timer_off"]);
        }
        "set_alarm" => {
            let parts: Vec<&str> = args
                .split(|c| c == ',' || c == ':' || c == ' ')
                .filter(|s| !s.is_empty())
                .collect();
            if parts.len() >= 2 {
                if let (Ok(h), Ok(m)) = (parts[0].parse::<i64>(), parts[1].parse::<i64>()) {
                    save_alarm(h, m);
                }
            }
        }
        "cancel_alarms" => cancel_all_alarms(),
        "set_timer" => {
            if let Ok(secs) = args.trim().parse::<u64>() {
                start_timer(secs, tx.clone());
            }
        }
        "set_bluetooth" => {
            let v = args.trim().to_ascii_lowercase();
            if matches!(v.as_str(), "on" | "true" | "1" | "вкл") {
                control_bluetooth(true);
            } else if matches!(v.as_str(), "off" | "false" | "0" | "выкл") {
                control_bluetooth(false);
            }
        }
        _ => warn!(tool = name, args, "atri-persona: unknown MCP tool ignored"),
    }
}

struct PersonaPlugin {
    sender: BusSender,
    busy: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    context: Arc<Mutex<ConversationContext>>,
}

impl AtriPlugin for PersonaPlugin {
    fn id(&self) -> &'static str {
        "atri-persona"
    }

    fn handle(&mut self, message: &AtriMessage) -> Vec<AtriMessage> {
        if message.message_type == MSG_STOP {
            self.cancelled.store(true, Ordering::SeqCst);
            return Vec::new();
        }
        if message.message_type != MSG_PERSONA_QUERY {
            return Vec::new();
        }
        let utterance = message
            .data
            .get("utterance")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if utterance.is_empty() || utterance.len() > 16 * 1024 {
            return Vec::new();
        }
        if self
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Vec::new();
        }

        let whisper = message
            .data
            .get("whisper")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let speaker_id = message
            .data
            .get("speaker_id")
            .and_then(|v| v.as_str())
            .unwrap_or("speaker_1")
            .to_string();
        let speaker_name = message
            .data
            .get("speaker_name")
            .and_then(|v| v.as_str())
            .unwrap_or("Собеседник 1")
            .to_string();
        self.cancelled.store(false, Ordering::SeqCst);
        let tx = self.sender.clone();
        let busy = Arc::clone(&self.busy);
        let cancelled = Arc::clone(&self.cancelled);
        let context = Arc::clone(&self.context);
        let _ = std::fs::write("/var/run/atrios/screen_mode", "thinking\n");
        let _ = Command::new("/usr/bin/pkill")
            .args(["-f", "light ring"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("/usr/bin/pkill")
            .args(["-f", "light screen"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        spawn_reaped("/usr/lib/atrios/light", &["ring", "violet_thinking"]);
        spawn_reaped("/usr/lib/atrios/light", &["screen", "eyes", "thinking"]);
        std::thread::spawn(move || {
            let _busy_guard = BusyGuard(busy);
            let (prompt_with_ctx, user_turn_id) = {
                let mut ctx = context.lock().unwrap_or_else(|e| e.into_inner());
                let hist = ctx.to_prompt_context(8);
                let tid = ctx.append("user", &utterance);
                let prompt = if hist.is_empty() {
                    utterance.clone()
                } else {
                    format!("Контекст недавнего диалога (помни предыдущие реплики и действия):\n{hist}\nТекущий запрос пользователя: {utterance}")
                };
                (prompt, tid)
            };
            let result = AiClient::load().and_then(|client| {
                let cancel = || cancelled.load(Ordering::SeqCst);
                client.chat_cancellable_for_speaker(&prompt_with_ctx, &speaker_id, &speaker_name, &cancel)
            });
            match result {
                Ok((raw_answer, emotion)) if !cancelled.load(Ordering::SeqCst) => {
                    let (answer, tools) = extract_mcp_tools(&raw_answer);
                    info!(
                        chars = answer.chars().count(),
                        tool_count = tools.len(),
                        "atri-persona: HTTPS response received"
                    );
                    let _ = tx.emit(AtriMessage::plugin_status("atri-persona", true, ""));
                    {
                        let mut ctx = context.lock().unwrap_or_else(|e| e.into_inner());
                        for (name, args) in &tools {
                            execute_mcp_tool(name, args, &tx);
                            let detail = if name == "set_volume" {
                                args.trim().trim_end_matches('%').parse::<i64>().ok()
                                    .map(|v| json!({"volumePercent": v.clamp(5, 100)}))
                            } else {
                                None
                            };
                            ctx.attach_receipt(user_turn_id, name, true, detail.as_ref());
                        }
                        if !answer.is_empty() {
                            ctx.append("assistant", &answer);
                        }
                    }
                    let spoken = if answer.is_empty() && !tools.is_empty() {
                        "Готово.".to_string()
                    } else {
                        answer
                    };
                    if !spoken.is_empty() {
                        let _ = tx.emit(AtriMessage::new(
                            MSG_SPEAK,
                            json!({
                                "utterance": spoken,
                                "lang": "ru-ru",
                                "whisper": whisper,
                                "emotion": emotion,
                                "source": "atri-persona",
                            }),
                        ));
                    }
                }
                Ok(_) => {}
                Err(_problem) if cancelled.load(Ordering::SeqCst) => {
                    info!("atri-persona: request cancelled by atri.stop");
                }
                Err(problem) => {
                    error!(%problem, "atri-persona: HTTPS request failed");
                    let _ = std::fs::write("/var/run/atrios/screen_mode", "clock\n");
                    let _ = Command::new("/usr/bin/pkill")
                        .args(["-f", "light ring"])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                    let _ = Command::new("/usr/bin/pkill")
                        .args(["-f", "light screen"])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                    let _ = Command::new("/usr/lib/atrios/light")
                        .args(["ring", "off"])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                    let _ = Command::new("/usr/lib/atrios/light")
                        .args(["screen", "clock"])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                    let _ = tx.emit(AtriMessage::new(
                        MSG_PLUGIN_ERROR,
                        json!({"plugin_id": "atri-persona", "error": problem}),
                    ));
                    let _ = tx.emit(AtriMessage::plugin_status("atri-persona", false, "HTTPS request failed"));
                }
            }
        });
        Vec::new()
    }
}


#[allow(dead_code)]
fn apply_gemini_live_visuals(kind: atri_plugin_sdk::gemini_live::GeminiEventKind) {
    use atri_plugin_sdk::gemini_live::GeminiEventKind;
    match kind {
        GeminiEventKind::Ready => {
            let _ = std::fs::write("/var/run/atrios/screen_mode", "listening\n");
            spawn_reaped("/usr/lib/atrios/light", &["ring", "fill", "0", "210", "130"]);
            spawn_reaped("/usr/lib/atrios/light", &["screen", "eyes", "listening"]);
        }
        GeminiEventKind::UserTextDelta => {
            let _ = std::fs::write("/var/run/atrios/screen_mode", "thinking\n");
            spawn_reaped("/usr/lib/atrios/light", &["ring", "violet_thinking"]);
            spawn_reaped("/usr/lib/atrios/light", &["screen", "eyes", "thinking"]);
        }
        GeminiEventKind::ModelTurnBegin | GeminiEventKind::ModelAudio => {
            let _ = std::fs::write("/var/run/atrios/screen_mode", "ai\n");
            spawn_reaped("/usr/lib/atrios/light", &["ring", "fill", "122", "90", "248"]);
            spawn_reaped("/usr/lib/atrios/light", &["screen", "eyes", "speaking"]);
        }
        GeminiEventKind::Interrupted | GeminiEventKind::TurnDone | GeminiEventKind::Error | GeminiEventKind::GoingAway => {
            let _ = std::fs::write("/var/run/atrios/screen_mode", "clock\n");
            spawn_reaped("/usr/lib/atrios/light", &["ring", "off"]);
            spawn_reaped("/usr/lib/atrios/light", &["screen", "clock"]);
        }
        GeminiEventKind::ToolCalls | GeminiEventKind::ModelTextDelta => {}
    }
}

struct BusyGuard(Arc<AtomicBool>);

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let (tx, rx) = bus_channel();
    let plugin = PersonaPlugin {
        sender: tx,
        busy: Arc::new(AtomicBool::new(false)),
        cancelled: Arc::new(AtomicBool::new(false)),
        context: Arc::new(Mutex::new(ConversationContext::new())),
    };
    run_service_plugin(plugin, rx).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_tool_parser_extracts_multiple_tools_and_cleans_speech() {
        let raw = "[tool:set_volume(60)] [tool:ymusic_wave()] Ставлю громкость 60 и включаю Мою волну!";
        let (clean, tools) = extract_mcp_tools(raw);
        assert_eq!(clean, "Ставлю громкость 60 и включаю Мою волну!");
        assert_eq!(
            tools,
            vec![
                ("set_volume".to_string(), "60".to_string()),
                ("ymusic_wave".to_string(), "".to_string()),
            ]
        );
    }
}
