use atrios_ovos_ai_client::AiClient;
use atrios_ovos_plugin_sdk::{
    bus_channel, run_service_plugin, BusSender, OvosMessage, OvosPlugin, MSG_PERSONA_QUERY,
    MSG_PLUGIN_ERROR, MSG_SPEAK, MSG_STOP,
};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tracing::{error, info};

struct PersonaPlugin {
    sender: BusSender,
    busy: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
}

impl OvosPlugin for PersonaPlugin {
    fn id(&self) -> &'static str {
        "ovos-persona"
    }

    fn handle(&mut self, message: &OvosMessage) -> Vec<OvosMessage> {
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
        self.cancelled.store(false, Ordering::SeqCst);
        let tx = self.sender.clone();
        let busy = Arc::clone(&self.busy);
        let cancelled = Arc::clone(&self.cancelled);
        std::thread::spawn(move || {
            let _busy_guard = BusyGuard(busy);
            let result = AiClient::load().and_then(|client| {
                let cancel = || cancelled.load(Ordering::SeqCst);
                client.chat_cancellable(&utterance, &cancel)
            });
            match result {
                Ok((answer, emotion)) if !cancelled.load(Ordering::SeqCst) => {
                    info!(chars = answer.chars().count(), "ovos-persona: HTTPS response received");
                    let _ = tx.emit(OvosMessage::plugin_status("ovos-persona", true, ""));
                    let _ = tx.emit(OvosMessage::new(
                        MSG_SPEAK,
                        json!({
                            "utterance": answer,
                            "lang": "ru-ru",
                            "whisper": whisper,
                            "emotion": emotion,
                            "source": "ovos-persona",
                        }),
                    ));
                }
                Ok(_) => {}
                Err(_problem) if cancelled.load(Ordering::SeqCst) => {
                    info!("ovos-persona: request cancelled by mycroft.stop");
                }
                Err(problem) => {
                    error!(%problem, "ovos-persona: HTTPS request failed");
                    let _ = std::fs::write("/var/run/atrios/screen_mode", "clock\n");
                    let _ = std::process::Command::new("/usr/bin/pkill")
                        .args(["-f", "light ring"])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                    let _ = std::process::Command::new("/usr/bin/pkill")
                        .args(["-f", "light screen"])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status();
                    let _ = std::process::Command::new("/usr/lib/atrios/light")
                        .args(["ring", "off"])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn();
                    let _ = std::process::Command::new("/usr/lib/atrios/light")
                        .args(["screen", "clock"])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn();
                    let _ = tx.emit(OvosMessage::new(
                        MSG_PLUGIN_ERROR,
                        json!({"plugin_id": "ovos-persona", "error": problem}),
                    ));
                    let _ = tx.emit(OvosMessage::plugin_status("ovos-persona", false, "HTTPS request failed"));
                }
            }
        });
        Vec::new()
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
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let (sender, rx) = bus_channel();
    match AiClient::load() {
        Ok(_) => { let _ = sender.emit(OvosMessage::plugin_status("ovos-persona", true, "")); }
        Err(problem) => {
            let _ = sender.emit(OvosMessage::new(
                MSG_PLUGIN_ERROR,
                json!({"plugin_id": "ovos-persona", "error": problem}),
            ));
            let _ = sender.emit(OvosMessage::plugin_status("ovos-persona", false, "AI is not configured"));
        }
    }
    let plugin = PersonaPlugin {
        sender,
        busy: Arc::new(AtomicBool::new(false)),
        cancelled: Arc::new(AtomicBool::new(false)),
    };
    run_service_plugin(plugin, rx).await
}
