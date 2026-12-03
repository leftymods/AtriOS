use atrios_ovos_plugin_sdk::{
    bus_channel, run_service_plugin, BusSender, OvosMessage, OvosPlugin, MSG_PERSONA_QUERY,
    MSG_STOP, MSG_UTTERANCE,
};
use std::os::unix::net::UnixDatagram;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::info;

struct IntentRouterPlugin {
    sender: BusSender,
    timer_cancel: Arc<AtomicBool>,
}

fn reset_visual_to_clock() {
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
}

fn adjust_volume(delta: i32) {
    use std::sync::atomic::AtomicU64;
    static LAST_VOL_MS: AtomicU64 = AtomicU64::new(0);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let prev = LAST_VOL_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(prev) < 600 {
        return;
    }
    LAST_VOL_MS.store(now_ms, Ordering::Relaxed);

    std::thread::spawn(move || {
        let cur = std::fs::read_to_string("/var/lib/atrios/volume")
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or(50);
        let next = (cur + delta).clamp(5, 100);
        let next_str = next.to_string();
        let _ = std::fs::write("/var/run/atrios/screen_mode", "clock\n");
        let _ = Command::new("/usr/bin/pkill")
            .args(["-f", "light screen"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("/usr/bin/pkill")
            .args(["-f", "light ring"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("/usr/lib/atrios/audio")
            .args(["volume", &next_str])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = Command::new("/usr/lib/atrios/light")
            .args(["screen", "clock"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    });
}
fn control_ymusic(arg: &str) {
    let _ = Command::new("/usr/lib/atrios/ymusic")
        .arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn control_bluetooth(enable: bool) {
    std::thread::spawn(move || {
        if !enable {
            if let Ok(sock) = UnixDatagram::unbound() {
                let _ = sock.send_to(b"pause", "/var/run/atrios/bt_cmd.sock");
            }
        }
        let action = if enable { "on" } else { "off" };
        let status = Command::new("/usr/lib/atrios/wireless")
            .args(["bt", "speaker", action])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let succeeded = status.map(|s| s.success()).unwrap_or(false);
        if enable && succeeded {
            let _ = Command::new("/usr/lib/atrios/wireless")
                .args(["bt", "pair", "120"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        } else if !enable && succeeded {
            let _ = Command::new("/usr/lib/atrios/wireless")
                .args(["bt", "hide"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    });
}

fn voice_preference_enabled(key: &str) -> bool {
    std::fs::read_to_string("/var/lib/atrios/voice-preferences.json")
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|prefs| prefs.get(key).and_then(serde_json::Value::as_bool))
        .unwrap_or(true)
}

fn quick_preference(intent: &RoutedIntent) -> Option<&'static str> {
    match intent {
        RoutedIntent::Stop => None,
        RoutedIntent::VolumeDelta(_) => Some("quick_volume"),
        RoutedIntent::Music("next" | "prev") => Some("quick_tracks"),
        RoutedIntent::Music("like" | "dislike") => Some("quick_favorites"),
        RoutedIntent::Music(_) => Some("quick_media"),
        RoutedIntent::Bluetooth(_) => Some("quick_bluetooth"),
        _ => None,
    }
}

fn local_time_ru() -> String {
    let out = Command::new("/bin/date")
        .arg("+%H:%M")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .unwrap_or_default();
    let parts: Vec<&str> = out.trim().split(':').collect();
    if parts.len() == 2 {
        let h: u32 = parts[0].parse().unwrap_or(0);
        let m: u32 = parts[1].parse().unwrap_or(0);
        format!("Сейчас {} часов {} минут", h, m)
    } else {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let h = (secs / 3600) % 24;
        let m = (secs / 60) % 60;
        format!("Сейчас {} часов {} минут", h, m)
    }
}

pub fn parse_timer_seconds(text: &str) -> Option<u64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if !words.iter().any(|w| w.starts_with("таймер")) {
        return None;
    }
    let mut num: Option<u64> = None;
    let mut mult: u64 = 60;
    for w in &words {
        if let Ok(n) = w.parse::<u64>() {
            num = Some(n);
        } else {
            match *w {
                "один" | "одну" | "одна" => num = Some(1),
                "два" | "две" => num = Some(2),
                "три" => num = Some(3),
                "четыре" => num = Some(4),
                "пять" => num = Some(5),
                "десять" => num = Some(10),
                "пятнадцать" => num = Some(15),
                "двадцать" => num = Some(20),
                "тридцать" => num = Some(30),
                _ => {}
            }
        }
        if w.starts_with("секунд") {
            mult = 1;
        } else if w.starts_with("минут") {
            mult = 60;
        } else if w.starts_with("час") {
            mult = 3600;
        }
    }
    num.filter(|&n| n > 0 && n <= 3600).map(|n| n * mult)
}

#[derive(Debug, PartialEq, Eq)]
pub enum RoutedIntent {
    Stop,
    VolumeDelta(i32),
    Music(&'static str),
    Bluetooth(bool),
    SpeakTime,
    SetTimer(u64),
    SpeakStatic(&'static str),
    Fallback,
}

pub fn route_russian_utterance(text: &str, quick_only: bool) -> RoutedIntent {
    let t = text.trim().to_lowercase().replace('ё', "е");
    if matches!(t.as_str(), "стоп" | "хватит" | "замолчи" | "отмена") {
        return RoutedIntent::Stop;
    }
    if t.contains("тише") || t.contains("потише") {
        return RoutedIntent::VolumeDelta(-10);
    }
    if t.contains("громче") || t.contains("погромче") {
        return RoutedIntent::VolumeDelta(10);
    }
    if t == "пауза" || t.contains("поставь на паузу") {
        return RoutedIntent::Music("pause");
    }
    if t == "продолжи" || t == "играй" || t.contains("включи музыку") {
        return RoutedIntent::Music("play");
    }
    if t == "дальше" || t == "следующий" || t.contains("следующий трек") {
        return RoutedIntent::Music("next");
    }
    if t == "назад" || t == "предыдущий" {
        return RoutedIntent::Music("prev");
    }
    if matches!(t.as_str(), "лайк" | "лайкни" | "нравится" | "мне нравится" | "поставь лайк") {
        return RoutedIntent::Music("like");
    }
    if matches!(t.as_str(), "дизлайк" | "не нравится" | "плохой трек") {
        return RoutedIntent::Music("dislike");
    }
    if matches!(t.as_str(), "включи блютуз" | "блютуз включи") {
        return RoutedIntent::Bluetooth(true);
    }
    if matches!(t.as_str(), "выключи блютуз" | "блютуз выключи") {
        return RoutedIntent::Bluetooth(false);
    }
    if quick_only {
        return RoutedIntent::Fallback;
    }
    if t.contains("который час") || t.contains("сколько времени") || t == "время" {
        return RoutedIntent::SpeakTime;
    }
    if let Some(secs) = parse_timer_seconds(&t) {
        return RoutedIntent::SetTimer(secs);
    }
    if t.contains("привет") || t.contains("здравствуй") {
        return RoutedIntent::SpeakStatic("Привет! Я на связи.");
    }
    if t.contains("ты тут") || t.contains("проверка") || t.contains("как дела") {
        return RoutedIntent::SpeakStatic("Я тут, слушаю тебя.");
    }
    if t.contains("помощь") || t.contains("что ты умеешь") {
        return RoutedIntent::SpeakStatic("Я могу сказать время, поставить таймер и управлять громкостью или музыкой.");
    }
    RoutedIntent::Fallback
}

impl OvosPlugin for IntentRouterPlugin {
    fn id(&self) -> &'static str {
        "ovos-intent-router"
    }

    fn handle(&mut self, message: &OvosMessage) -> Vec<OvosMessage> {
        if message.message_type == MSG_STOP {
            self.timer_cancel.store(true, Ordering::SeqCst);
            return Vec::new();
        }
        if message.message_type != MSG_UTTERANCE {
            return Vec::new();
        }
        let utterance = message
            .data
            .get("utterances")
            .and_then(|u| u.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if utterance.is_empty() {
            return Vec::new();
        }
        let whisper = message
            .data
            .get("whisper")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let quick = message
            .data
            .get("quick_command")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let intent = route_russian_utterance(utterance, quick);
        if quick && quick_preference(&intent).is_some_and(|key| !voice_preference_enabled(key)) {
            info!(%utterance, ?intent, "ovos-intent-router: quick command disabled in voice preferences");
            return Vec::new();
        }
        info!(%utterance, ?intent, whisper, "ovos-intent-router: matched intent");

        match intent {
            RoutedIntent::Stop => {
                reset_visual_to_clock();
                vec![OvosMessage::stop()]
            }
            RoutedIntent::VolumeDelta(d) => {
                adjust_volume(d);
                Vec::new()
            }
            RoutedIntent::Music(cmd) => {
                control_ymusic(cmd);
                reset_visual_to_clock();
                Vec::new()
            }
            RoutedIntent::Bluetooth(enable) => {
                control_bluetooth(enable);
                reset_visual_to_clock();
                Vec::new()
            }
            RoutedIntent::SpeakTime => vec![OvosMessage::speak(local_time_ru(), "ru-ru", whisper)],
            RoutedIntent::SetTimer(secs) => {
                let cancel = Arc::new(AtomicBool::new(false));
                self.timer_cancel = Arc::clone(&cancel);
                let tx = self.sender.clone();
                std::thread::spawn(move || {
                    for _ in 0..secs {
                        if cancel.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    if !cancel.load(Ordering::Relaxed) {
                        let sound_id = std::fs::read_to_string("/var/lib/atrios/alert_sounds.json")
                            .ok()
                            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                            .and_then(|v| v.get("timer").and_then(serde_json::Value::as_str).map(str::to_string))
                            .unwrap_or_else(|| "crystal_pulse".into());
                        let wav = format!("/usr/share/atrios/sounds/{sound_id}.wav");
                        if std::path::Path::new(&wav).is_file() {
                            let _ = Command::new("/usr/bin/aplay")
                                .args(["-q", "-D", "default", &wav])
                                .stdin(Stdio::null())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .status();
                        }
                        let _ = tx.emit(OvosMessage::speak("Таймер завершён!", "ru-ru", false));
                    }
                });
                let reply = if secs < 60 {
                    format!("Ставлю таймер на {} секунд", secs)
                } else {
                    format!("Ставлю таймер на {} минут", secs / 60)
                };
                vec![OvosMessage::speak(reply, "ru-ru", whisper)]
            }
            RoutedIntent::SpeakStatic(s) => vec![OvosMessage::speak(s, "ru-ru", whisper)],
            RoutedIntent::Fallback => {
                if quick {
                    Vec::new()
                } else {
                    vec![OvosMessage::new(
                        MSG_PERSONA_QUERY,
                        serde_json::json!({
                            "utterance": utterance,
                            "lang": "ru-ru",
                            "whisper": whisper,
                        }),
                    )]
                }
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let (sender, rx) = bus_channel();
    let plugin = IntentRouterPlugin {
        sender,
        timer_cancel: Arc::new(AtomicBool::new(false)),
    };
    run_service_plugin(plugin, rx).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_core_russian_intents() {
        assert_eq!(route_russian_utterance("стоп", false), RoutedIntent::Stop);
        assert_eq!(route_russian_utterance("тише", true), RoutedIntent::VolumeDelta(-10));
        assert_eq!(route_russian_utterance("громче", true), RoutedIntent::VolumeDelta(10));
        assert_eq!(route_russian_utterance("дальше", true), RoutedIntent::Music("next"));
        assert_eq!(route_russian_utterance("лайк", true), RoutedIntent::Music("like"));
        assert_eq!(route_russian_utterance("дизлайк", true), RoutedIntent::Music("dislike"));
        assert_eq!(route_russian_utterance("не нравится", true), RoutedIntent::Music("dislike"));
        assert_eq!(route_russian_utterance("включи блютуз", true), RoutedIntent::Bluetooth(true));
        assert_eq!(route_russian_utterance("выключи блютуз", true), RoutedIntent::Bluetooth(false));
        assert_eq!(quick_preference(&RoutedIntent::Music("like")), Some("quick_favorites"));
        assert_eq!(quick_preference(&RoutedIntent::Bluetooth(true)), Some("quick_bluetooth"));
        assert_eq!(route_russian_utterance("который час", false), RoutedIntent::SpeakTime);
        assert_eq!(route_russian_utterance("поставь таймер на 5 минут", false), RoutedIntent::SetTimer(300));
        assert_eq!(route_russian_utterance("поставь таймер на 10 секунд", false), RoutedIntent::SetTimer(10));
        assert_eq!(route_russian_utterance("привет", false), RoutedIntent::SpeakStatic("Привет! Я на связи."));
    }
}
