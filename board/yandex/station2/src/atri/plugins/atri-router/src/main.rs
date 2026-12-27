use atri_plugin_sdk::assistant_policies::{short_music_command, ShortMusicCommand};
use atri_plugin_sdk::music_services::{
    is_valid_stream_url, match_radio_preset, radio_browser_search_url, BUILTIN_RADIO_PRESETS,
};
use atri_plugin_sdk::{
    bus_channel, run_service_plugin, AtriMessage, AtriPlugin, BusSender, MSG_PERSONA_QUERY,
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
    alarm_cancel: Arc<AtomicBool>,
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
const RADIO_PID_FILE: &str = "/var/run/atrios/radio.pid";
const RADIO_STATUS_FILE: &str = "/var/run/atrios/radio_status.json";

/// Instant 90 ms 1174.66 Hz confirmation ping for zero-latency offline local commands
/// (ported from takt-speaker/server/chime.py — pure PCM, no audio files needed).
#[allow(dead_code)]
fn play_confirm_chime() {
    std::thread::spawn(|| {
        const SR: usize = 24_000;
        const N: usize = (SR * 9) / 100; // 90 ms
        let mut pcm = Vec::with_capacity(N * 2);
        let fade = (SR * 8) / 1000;
        for i in 0..N {
            let env = if i < fade {
                i as f32 / fade as f32
            } else if i + fade > N {
                (N - i) as f32 / fade as f32
            } else {
                1.0
            };
            let s = (2.0 * std::f32::consts::PI * 1174.66 * (i as f32 / SR as f32)).sin()
                * env
                * 0.28
                * 32767.0;
            pcm.extend_from_slice(&(s as i16).to_le_bytes());
        }
        if let Ok(mut child) = Command::new("/usr/bin/aplay")
            .args(["-q", "-D", "default", "-t", "raw", "-f", "S16_LE", "-r", "24000", "-c", "1"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                let _ = stdin.write_all(&pcm);
            }
            let _ = child.wait();
        }
    });
}

/// Real-time Radio Browser API lookup for lesser-known Russian stations
/// (ported from takt-speaker/server/music.py).
#[allow(dead_code)]
fn lookup_radio_browser_station(query: &str) -> Option<(String, String)> {
    let q = query.trim();
    if q.is_empty() || !std::path::Path::new("/usr/bin/python3").is_file() {
        return None;
    }
    let url = radio_browser_search_url(q);
    let script = format!(
        "import json, urllib.request\nreq=urllib.request.Request({url:?}, headers={{'User-Agent':'AtriOS-Radio/1.0'}})\nwith urllib.request.urlopen(req, timeout=4.0) as r:\n    items=json.loads(r.read().decode('utf-8'))\nfor it in items:\n    u=str(it.get('url_resolved') or it.get('url') or '').strip()\n    n=str(it.get('name') or '').strip()\n    if u.startswith(('http://','https://')):\n        print(n+'\\t'+u)\n        break\n"
    );
    let out = Command::new("/usr/bin/python3")
        .args(["-c", &script])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let line = String::from_utf8_lossy(&out.stdout).lines().next()?.trim().to_string();
    let (name, stream) = line.split_once('\t')?;
    if is_valid_stream_url(stream) {
        Some((name.trim().to_string(), stream.trim().to_string()))
    } else {
        None
    }
}

fn speak_no_followup(text: impl Into<String>, whisper: bool) -> AtriMessage {
    let mut m = AtriMessage::speak(text.into(), "ru-ru", whisper);
    if let Some(obj) = m.data.as_object_mut() {
        obj.insert("no_followup".into(), serde_json::json!(true));
    }
    m
}

fn stop_internet_radio() {
    if let Ok(pid_txt) = std::fs::read_to_string(RADIO_PID_FILE) {
        let pid = pid_txt.trim();
        if !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) {
            let _ = Command::new("/bin/kill")
                .args(["-TERM", pid])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    let _ = Command::new("/usr/bin/pkill")
        .args(["-f", "AtriOS-Radio/1.0"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = std::fs::remove_file(RADIO_PID_FILE);
    let _ = std::fs::remove_file(RADIO_STATUS_FILE);
}

fn play_internet_radio(id: &'static str, name: &'static str, url: &'static str) {
    if !is_valid_stream_url(url) {
        return;
    }
    stop_internet_radio();
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let status = serde_json::json!({
        "state": "playing",
        "id": id,
        "name": name,
        "url": url,
        "updated_ms": now_ms,
    });
    let _ = std::fs::create_dir_all("/var/run/atrios");
    let _ = std::fs::write(RADIO_STATUS_FILE, status.to_string());
    // Single source of truth: hand off to /usr/lib/atrios/ymusic radio <url>
    // so app pill, audio-reactive blob, prev/next arrows, and Ynison headphone guard stay in sync!
    if std::path::Path::new("/usr/lib/atrios/ymusic").is_file() {
        let _ = Command::new("/usr/lib/atrios/ymusic")
            .args(["radio", url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        return;
    }
    control_ymusic("pause");
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let status = serde_json::json!({
        "state": "playing",
        "id": id,
        "name": name,
        "url": url,
        "updated_ms": now_ms,
    });
    let _ = std::fs::create_dir_all("/var/run/atrios");
    let _ = std::fs::write(RADIO_STATUS_FILE, status.to_string());
    // Use native speaker stack (python3 HTTP stream -> /usr/bin/atri-mp3dec -> /usr/bin/aplay)
    // because ffmpeg/mpg123 are not installed on the AtriOS rootfs.
    let child = if std::path::Path::new("/usr/bin/ffmpeg").is_file() {
        Command::new("/usr/bin/ffmpeg")
            .args(["-nostdin", "-loglevel", "quiet", "-i", url, "-f", "alsa", "default"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    } else if std::path::Path::new("/usr/bin/atri-mp3dec").is_file()
        && std::path::Path::new("/usr/bin/python3").is_file()
    {
        let script = format!(
            "import ssl, subprocess, urllib.request\nctx=ssl.create_default_context()\nctx.check_hostname=False\nctx.verify_mode=ssl.CERT_NONE\nreq=urllib.request.Request({url:?}, headers={{'User-Agent':'AtriOS-Radio/1.0','Icy-MetaData':'0'}})\nr=urllib.request.urlopen(req, timeout=15, context=ctx)\nd=subprocess.Popen(['/usr/bin/atri-mp3dec'], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)\na=subprocess.Popen(['/usr/bin/aplay','-q','-t','raw','-f','S16_LE','-r','44100','-c','2'], stdin=d.stdout, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)\nd.stdout.close()\nwhile True:\n    b=r.read(16384)\n    if not b: break\n    d.stdin.write(b)\n"
        );
        Command::new("/usr/bin/python3")
            .args(["-u", "-c", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    } else {
        Command::new("mpg123")
            .args(["-q", url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    };
    if let Ok(c) = child {
        let _ = std::fs::write(RADIO_PID_FILE, format!("{}\n", c.id()));
    }
}

fn control_ymusic(arg: &str) {
    let _ = Command::new("/usr/lib/atrios/ymusic")
        .arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn control_ymusic_args(args: &[&str]) {
    let _ = Command::new("/usr/lib/atrios/ymusic")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn set_volume_exact(pct: i32) {
    let clamped = pct.clamp(0, 100);
    let _ = Command::new("/usr/lib/atrios/audio")
        .args(["volume", &clamped.to_string()])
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
    VolumeSet(i32),
    Music(&'static str),
    MusicStation {
        seed: &'static str,
        label: &'static str,
    },
    MusicSearch(String),
    Radio {
        id: &'static str,
        name: &'static str,
        url: &'static str,
    },
    RadioStep(i32),
    RadioList,
    StopRadio,
    Bluetooth(bool),
    SpeakTime,
    SetTimer(u64),
    CancelTimer,
    SetAlarm { hour: u32, minute: u32 },
    ListAlarms,
    CancelAlarm,
    SpeakStatic(&'static str),
    Fallback,
}

fn match_wave_mood(t: &str) -> Option<(&'static str, &'static str)> {
    const TABLE: &[(&[&str], &str, &str)] = &[
        (&["энергич", "бодр", "драйв", "пободрее", "повеселее", "весел", "радост", "позитив"], "mood:energetic", "энергичную"),
        (&["грустн", "печаль", "лирич", "меланхол", "тоск"], "mood:sad", "грустную"),
        (&["лайтов", "лайт", "спокойн", "чиллаут", "чилл", "релакс", "тихо", "отдых", "мягк"], "mood:calm", "спокойную"),
        (&["романт", "любв", "нежно", "влюблен"], "mood:love", "романтичную"),
        (&["вечерин", "танцев", "тусов", "диско", "клуб"], "activity:party", "для вечеринки"),
        (&["бег", "трениров", "спорт", "зал", "фитнес", "воркаут"], "activity:run", "для тренировки"),
        (&["работ", "учеб", "фокус", "фон", "концентрац"], "activity:work-background", "для работы"),
        (&["для сна", "перед сном", "колыбель", "заснут", "спат"], "activity:sleep", "для сна"),
        (&["дорог", "машин", "поездк", "рул"], "activity:driving", "в дорогу"),
        (&["рок", "rock"], "genre:rock", "рок"),
        (&["поп", "pop"], "genre:pop", "поп"),
        (&["рэп", "реп", "хип хоп", "rap"], "genre:rap", "рэп"),
        (&["электрон", "техно", "хаус", "electronic"], "genre:electronic", "электронную"),
        (&["джаз", "jazz"], "genre:jazz", "джаз"),
        (&["классик", "classical"], "genre:classical", "классику"),
        (&["лоуфай", "лофай", "lofi"], "genre:lofi", "лоуфай"),
        (&["инди", "indie"], "genre:indie", "инди"),
        (&["метал", "metal"], "genre:metal", "метал"),
    ];
    for (kws, seed, label) in TABLE {
        if kws.iter().any(|kw| t.contains(kw)) {
            return Some((seed, label));
        }
    }
    None
}

fn parse_exact_volume(t: &str) -> Option<i32> {
    if matches!(t, "выключи звук" | "без звука" | "убери звук" | "звук на ноль") {
        return Some(0);
    }
    let prefixes = [
        "громкость на ",
        "поставь громкость на ",
        "поставь громкость ",
        "сделай громкость на ",
        "сделай громкость ",
        "громкость ",
        "звук на ",
        "звук ",
    ];
    for p in prefixes {
        if let Some(rest) = t.strip_prefix(p) {
            let tok = rest.split_whitespace().next()?;
            if let Ok(n) = tok.trim_end_matches('%').parse::<i32>() {
                if (0..=100).contains(&n) {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn match_radio_command(t: &str) -> Option<&'static atri_plugin_sdk::music_services::RadioPreset> {
    const INTERNET_PREFIXES: &[&str] = &[
        "включи интернет радио",
        "поставь интернет радио",
        "запусти интернет радио",
        "играй интернет радио",
        "интернет радио",
    ];
    for prefix in INTERNET_PREFIXES {
        if let Some(rest) = t.strip_prefix(prefix) {
            let q = rest.trim();
            return if q.is_empty() {
                BUILTIN_RADIO_PRESETS.first()
            } else {
                match_radio_preset(q).or_else(|| BUILTIN_RADIO_PRESETS.first())
            };
        }
    }
    const PLAIN_PREFIXES: &[&str] = &[
        "включи радио",
        "поставь радио",
        "запусти радио",
        "играй радио",
        "радио",
    ];
    for prefix in PLAIN_PREFIXES {
        if let Some(rest) = t.strip_prefix(prefix) {
            let q = rest.trim();
            if q.is_empty() {
                return BUILTIN_RADIO_PRESETS.first();
            }
            if let Some(p) = match_radio_preset(q) {
                return Some(p);
            }
            if let Some((_name, url)) = lookup_radio_browser_station(q) {
                let _ = Command::new("/usr/lib/atrios/ymusic")
                    .args(["radio", &url])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            }
            return None;
        }
    }
    // Match spoken FM frequencies and station names even without the word "радио"
    // (Vosk outputs Russian words like "сто два эфэм", "хит фм", "европа плюс", "рекорд", etc.)
    const RADIO_TRIGGERS: &[&str] = &[
        "102", "сто два", "сто втором", " fm", " фм", "эфэм", "эф эм", "fm ", "фм ",
        "европа плюс", "европу плюс", "русское радио", "хит фм", "маруся", "радио ваня",
        "рекорд", "radio record", "дфм", "dfm", "наше радио", "монте карло", "релакс фм",
        "ретро фм", "радио 7", "шансон", "дорожное радио", "радио маяк", "вести фм", "юмор фм",
        "авторадио", "авто радио", "серебряный дождь", "дождь", "бизнес фм", "бизнес fm", "бфм",
        "максимум", "maximum", "радио джаз", "джаз", "jazz",
        "лоуфай", "lofi", "радио парадайз", "classic vinyl",
    ];
    if RADIO_TRIGGERS.iter().any(|kw| t.contains(kw))
        || (t.contains("радио")
            && !t.contains("про радио")
            && !t.contains("что такое радио")
            && !t.contains("расскажи"))
    {
        let normalized = t
            .replace("сто втором", "102")
            .replace("сто два", "102")
            .replace("эфэм", "fm")
            .replace("эф эм", "fm")
            .replace("фм", "fm");
        if normalized.contains("102") {
            return BUILTIN_RADIO_PRESETS.iter().find(|p| p.id == "ru_humor_fm")
                .or_else(|| BUILTIN_RADIO_PRESETS.first());
        }
        let stripped = normalized
            .strip_prefix("играй ")
            .or_else(|| normalized.strip_prefix("включи "))
            .or_else(|| normalized.strip_prefix("поставь "))
            .or_else(|| normalized.strip_prefix("запусти "))
            .or_else(|| normalized.strip_prefix("на "))
            .unwrap_or(&normalized);
        if let Some(p) = match_radio_preset(stripped) {
            return Some(p);
        }
        return BUILTIN_RADIO_PRESETS.first();
    }
    None
}

const ALARMS_FILE: &str = "/var/lib/atrios/alarms.json";

#[derive(Debug, Clone)]
struct AlarmEntry {
    hour: u32,
    minute: u32,
    last_fired_day: u64,
}

fn load_alarms() -> Vec<AlarmEntry> {
    let Ok(txt) = std::fs::read_to_string(ALARMS_FILE) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else { return Vec::new() };
    let Some(arr) = v.as_array() else { return Vec::new() };
    arr.iter()
        .filter_map(|item| {
            let h = item.get("hour")?.as_u64()? as u32;
            let m = item.get("minute")?.as_u64()? as u32;
            let d = item.get("last_fired_day").and_then(|x| x.as_u64()).unwrap_or(0);
            if h < 24 && m < 60 { Some(AlarmEntry { hour: h, minute: m, last_fired_day: d }) } else { None }
        })
        .collect()
}

fn save_alarms(alarms: &[AlarmEntry]) {
    let _ = std::fs::create_dir_all("/var/lib/atrios/atri");
    let arr: Vec<serde_json::Value> = alarms
        .iter()
        .map(|a| serde_json::json!({ "hour": a.hour, "minute": a.minute, "last_fired_day": a.last_fired_day }))
        .collect();
    if let Ok(s) = serde_json::to_string_pretty(&arr) {
        let _ = std::fs::write(ALARMS_FILE, s);
    }
}

fn generate_alarm_chime_wav(path: &str) {
    // Pleasant 2-second rising harmonic chime (C5-E5-G5-C6, 16kHz mono PCM WAV)
    let sr: u32 = 16000;
    let total = sr * 2;
    let notes: &[(f32, f32, f32)] = &[
        (0.00, 0.45, 523.25),
        (0.40, 0.45, 659.25),
        (0.80, 0.45, 783.99),
        (1.20, 0.80, 1046.50),
    ];
    let mut pcm = Vec::with_capacity((total as usize) * 2);
    for i in 0..total {
        let t = i as f32 / sr as f32;
        let mut s = 0.0f32;
        for &(start, dur, freq) in notes {
            if t >= start && t <= start + dur {
                let dt = t - start;
                let env = (dt / 0.015).min(1.0) * (-dt * 4.5).exp();
                s += env * (0.7 * (2.0 * std::f32::consts::PI * freq * dt).sin()
                    + 0.3 * (2.0 * std::f32::consts::PI * freq * 2.0 * dt).sin());
            }
        }
        let sample = (s.clamp(-1.0, 1.0) * 22000.0) as i16;
        pcm.extend_from_slice(&sample.to_le_bytes());
    }
    let data_len = pcm.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sr.to_le_bytes());
    wav.extend_from_slice(&(sr * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(&pcm);
    let _ = std::fs::write(path, wav);
}

fn play_alarm_sound_file() {
    let sound_id = std::fs::read_to_string("/var/lib/atrios/alert_sounds.json")
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("alarm").and_then(serde_json::Value::as_str).map(str::to_string))
        .unwrap_or_else(|| "crystal_pulse".into());
    let custom_wav = format!("/usr/share/atrios/sounds/{sound_id}.wav");
    let wav = if std::path::Path::new(&custom_wav).is_file() {
        custom_wav
    } else {
        let fb = "/tmp/atrios_alarm_chime.wav".to_string();
        if !std::path::Path::new(&fb).is_file() {
            generate_alarm_chime_wav(&fb);
        }
        fb
    };
    let _ = Command::new("/usr/bin/aplay")
        .args(["-q", "-D", "default", &wav])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn local_hm_and_day() -> (u32, u32, u64) {
    let out = Command::new("date").args(["+%H %M %j"]).output().ok();
    if let Some(o) = out {
        let s = String::from_utf8_lossy(&o.stdout);
        let parts: Vec<u32> = s.split_whitespace().filter_map(|p| p.parse::<u32>().ok()).collect();
        if parts.len() == 3 {
            return (parts[0], parts[1], parts[2] as u64);
        }
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let day = secs / 86400;
    let tod = secs % 86400;
    (((tod / 3600) % 24) as u32, ((tod % 3600) / 60) as u32, day)
}

fn parse_alarm_hh_mm(t: &str) -> Option<(u32, u32)> {
    let prefixes = [
        "поставь будильник на ",
        "установи будильник на ",
        "заведи будильник на ",
        "будильник на ",
        "разбуди меня в ",
        "разбуди в ",
    ];
    let rest = prefixes.iter().find_map(|p| t.strip_prefix(p))?.trim();
    let nums: Vec<u32> = rest
        .split_whitespace()
        .filter_map(|tok| tok.parse::<u32>().ok())
        .collect();
    if nums.is_empty() {
        return None;
    }
    let h = nums[0];
    let m = nums.get(1).copied().unwrap_or(0);
    if h < 24 && m < 60 { Some((h, m)) } else { None }
}

pub fn route_russian_utterance(text: &str, quick_only: bool) -> RoutedIntent {
    let t: String = text
        .trim()
        .to_lowercase()
        .replace('ё', "е")
        .chars()
        .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if matches!(t.as_str(), "стоп" | "хватит" | "замолчи" | "отмена") {
        return RoutedIntent::Stop;
    }
    if t.contains("тише") || t.contains("потише") {
        return RoutedIntent::VolumeDelta(-10);
    }
    if t.contains("громче") || t.contains("погромче") {
        return RoutedIntent::VolumeDelta(10);
    }
    match short_music_command(&t, &["атри"]) {
        ShortMusicCommand::Pause => return RoutedIntent::Music("pause"),
        ShortMusicCommand::Resume => return RoutedIntent::Music("play"),
        ShortMusicCommand::Next => return RoutedIntent::Music("next"),
        ShortMusicCommand::Stop => return RoutedIntent::Music("pause"),
        ShortMusicCommand::None => {}
    }
    if matches!(
        t.as_str(),
        "пауза"
            | "паузу"
            | "на паузу"
            | "поставь паузу"
            | "сделай паузу"
            | "приостанови"
            | "выключай"
            | "выключаю"
            | "выключи"
            | "музыку выключи"
            | "хватит музыки"
            | "стоп музыка"
    ) || t.contains("поставь на паузу")
        || t.contains("музыку на паузу")
        || t.contains("останови музыку")
        || t.contains("выключи музыку")
        || t.contains("выключай музыку")
        || t.starts_with("пауза ")
    {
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
    if matches!(
        t.as_str(),
        "лайк" | "лайкни" | "нравится" | "мне нравится" | "мне это нравится" | "поставь лайк" | "поставь лайк этому треку" | "добавь в любимые" | "добавь в избранное" | "классный трек" | "крутой трек" | "классная песня" | "супер трек"
    ) {
        return RoutedIntent::Music("like");
    }
    if matches!(
        t.as_str(),
        "дизлайк" | "дизлайкни" | "не нравится" | "мне не нравится" | "не нравится эта песня" | "не нравится этот трек" | "плохой трек" | "поставь дизлайк" | "убери из рекомендаций" | "убери лайк"
    ) {
        return RoutedIntent::Music("dislike");
    }
    if matches!(
        t.as_str(),
        "повтор" | "на повтор" | "повтори трек" | "включи повтор" | "еще раз эту песню"
    ) {
        return RoutedIntent::Music("repeat");
    }
    if matches!(
        t.as_str(),
        "что сейчас играет" | "что играет" | "какой трек" | "что за песня" | "кто поет"
    ) {
        return RoutedIntent::Music("now");
    }
    if let Some(vol) = parse_exact_volume(&t) {
        return RoutedIntent::VolumeSet(vol);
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
    if matches!(t.as_str(), "выключи радио" | "останови радио" | "стоп радио") {
        return RoutedIntent::StopRadio;
    }
    if matches!(
        t.as_str(),
        "список радио" | "какое радио есть" | "какие есть радиостанции" | "какие радиостанции" | "перечисли радио"
    ) {
        return RoutedIntent::RadioList;
    }
    if matches!(t.as_str(), "следующее радио" | "следующая станция" | "переключи радио" | "другое радио") {
        return RoutedIntent::RadioStep(1);
    }
    if matches!(t.as_str(), "предыдущее радио" | "предыдущая станция") {
        return RoutedIntent::RadioStep(-1);
    }
    if let Some(preset) = match_radio_command(&t) {
        return RoutedIntent::Radio {
            id: preset.id,
            name: preset.name,
            url: preset.url,
        };
    }
    if t.contains("мою волну") || t.contains("моя волна") || t.contains("твою волну") || t == "включи волну" || t == "играй волну" || t == "поставь волну" {
        if t.contains("лайков") || t.contains("лайкнут") || t.contains("из лайков") || t.contains("любим") {
            return RoutedIntent::Music("likes");
        }
        if let Some((seed, label)) = match_wave_mood(&t) {
            return RoutedIntent::MusicStation { seed, label };
        }
        return RoutedIntent::Music("wave");
    }
    if matches!(
        t.as_str(),
        "мои лайки" | "любимые треки" | "включи любимое" | "включи мне нравится" | "играй мне нравится" | "включи лайки" | "играй лайки"
    ) {
        return RoutedIntent::Music("likes");
    }
    for prefix in ["включи песню ", "поставь песню ", "включи трек ", "поставь трек ", "найди песню ", "найди трек ", "сыграй песню ", "сыграй "] {
        if let Some(rest) = t.strip_prefix(prefix) {
            let q = rest.trim();
            if !q.is_empty() && q.len() <= 140 {
                return RoutedIntent::MusicSearch(q.to_string());
            }
        }
    }
    for prefix in ["включи ", "поставь "] {
        if let Some(rest) = t.strip_prefix(prefix) {
            let q = rest.trim();
            if !q.is_empty() && q.len() <= 140 {
                const NON_MUSIC: &[&str] = &[
                    "волн", "радио", "фм", "fm", "лайк", "любим", "мне нравится", "музык",
                    "блютуз", "bluetooth", "повтор", "таймер", "будильник", "паузу", "на паузу",
                    "свет", "ламп", "розетк", "режим", "телевизор", "чайник", "кондиционер",
                    "экран", "подсветк", "звук", "громк", "тиш", "шепот", "эмоц",
                ];
                if !NON_MUSIC.iter().any(|k| q.contains(k)) {
                    return RoutedIntent::MusicSearch(q.to_string());
                }
            }
        }
    }
    if matches!(t.as_str(), "отмени будильник" | "удали будильник" | "выключи будильник" | "сбрось будильник" | "удали все будильники") {
        return RoutedIntent::CancelAlarm;
    }
    if matches!(t.as_str(), "какие будильники" | "список будильников" | "мои будильники" | "на когда будильник") {
        return RoutedIntent::ListAlarms;
    }
    if let Some((hour, minute)) = parse_alarm_hh_mm(&t) {
        return RoutedIntent::SetAlarm { hour, minute };
    }
    if matches!(t.as_str(), "отмени таймер" | "удали таймер" | "выключи таймер" | "сбрось таймер") {
        return RoutedIntent::CancelTimer;
    }
    if t.contains("который час") || t.contains("сколько времени") || t == "время" {
        return RoutedIntent::SpeakTime;
    }
    if let Some(secs) = parse_timer_seconds(&t) {
        return RoutedIntent::SetTimer(secs);
    }
    RoutedIntent::Fallback
}

impl AtriPlugin for IntentRouterPlugin {
    fn id(&self) -> &'static str {
        "atri-router"
    }

    fn handle(&mut self, message: &AtriMessage) -> Vec<AtriMessage> {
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
        let speaker_id = message
            .data
            .get("speaker_id")
            .and_then(|v| v.as_str())
            .unwrap_or("speaker_1");
        let speaker_name = message
            .data
            .get("speaker_name")
            .and_then(|v| v.as_str())
            .unwrap_or("Собеседник 1");

        let intent = route_russian_utterance(utterance, quick);
        if quick && quick_preference(&intent).is_some_and(|key| !voice_preference_enabled(key)) {
            info!(%utterance, ?intent, "atri-router: quick command disabled in voice preferences");
            return Vec::new();
        }
        info!(%utterance, ?intent, whisper, "atri-router: matched intent");

        match intent {
            RoutedIntent::Stop => {
                stop_internet_radio();
                reset_visual_to_clock();
                vec![AtriMessage::stop()]
            }
            RoutedIntent::VolumeDelta(d) => {
                adjust_volume(d);
                Vec::new()
            }
            RoutedIntent::VolumeSet(vol) => {
                set_volume_exact(vol);
                vec![AtriMessage::speak(format!("Громкость {vol} процентов"), "ru-ru", whisper)]
            }
            RoutedIntent::Music(cmd) => {
                if matches!(cmd, "play" | "pause" | "next" | "prev" | "stop" | "wave" | "likes") {
                    stop_internet_radio();
                }
                control_ymusic(cmd);
                reset_visual_to_clock();
                match cmd {
                    "like" => vec![speak_no_followup("Поставила лайк!", whisper)],
                    "dislike" => vec![speak_no_followup("Дизлайк, пропускаю трек.", whisper)],
                    "wave" => vec![speak_no_followup("Включаю Мою волну!", whisper)],
                    "likes" => vec![speak_no_followup("Включаю твои лайки!", whisper)],
                    "repeat" => vec![speak_no_followup("Переключила повтор трека.", whisper)],
                    _ => Vec::new(),
                }
            }
            RoutedIntent::MusicStation { seed, label } => {
                stop_internet_radio();
                control_ymusic_args(&["station", seed]);
                reset_visual_to_clock();
                vec![speak_no_followup(format!("Включаю Мою волну: {label}!"), whisper)]
            }
            RoutedIntent::MusicSearch(q) => {
                stop_internet_radio();
                control_ymusic_args(&["search", &q]);
                reset_visual_to_clock();
                vec![speak_no_followup(format!("Ищу и включаю {q}"), whisper)]
            }
            RoutedIntent::Radio { id, name, url } => {
                if let Some(idx) = BUILTIN_RADIO_PRESETS.iter().position(|p| p.id == id) {
                    let _ = std::fs::write("/var/run/atrios/radio_idx", format!("{idx}\n"));
                }
                play_internet_radio(id, name, url);
                reset_visual_to_clock();
                play_confirm_chime();
                vec![speak_no_followup(format!("Включаю радио {name}"), whisper)]
            }
            RoutedIntent::RadioStep(delta) => {
                let cur = std::fs::read_to_string("/var/run/atrios/radio_idx")
                    .ok()
                    .and_then(|s| s.trim().parse::<isize>().ok())
                    .unwrap_or(0);
                let len = BUILTIN_RADIO_PRESETS.len() as isize;
                let next = (cur + delta as isize).rem_euclid(len) as usize;
                let p = &BUILTIN_RADIO_PRESETS[next];
                let _ = std::fs::write("/var/run/atrios/radio_idx", format!("{next}\n"));
                play_internet_radio(p.id, p.name, p.url);
                reset_visual_to_clock();
                play_confirm_chime();
                vec![speak_no_followup(format!("Переключаю на {0}", p.name), whisper)]
            }
            RoutedIntent::RadioList => {
                vec![AtriMessage::speak(
                    "Доступно 24 бесплатные станции: Европа Плюс, Русское Радио, Хит FM, Маруся ФМ, Радио Рекорд, DFM, Наше Радио, Монте-Карло, Relax FM, Ретро ФМ, Радио 7, Шансон, Дорожное, Маяк, Вести FM, Юмор FM 102 и Lofi 24/7.",
                    "ru-ru",
                    whisper,
                )]
            }
            RoutedIntent::StopRadio => {
                stop_internet_radio();
                reset_visual_to_clock();
                vec![AtriMessage::speak("Радио выключено.", "ru-ru", whisper)]
            }
            RoutedIntent::CancelTimer => {
                self.timer_cancel.store(true, Ordering::SeqCst);
                self.alarm_cancel.store(true, Ordering::SeqCst);
                let _ = std::fs::remove_file("/var/run/atrios/timers.json");
                let _ = std::fs::remove_file("/var/run/atrios/timer_display.json");
                let _ = Command::new("/usr/lib/atrios/light").args(["screen", "timer_off"]).spawn();
                vec![AtriMessage::speak("Таймер отменён.", "ru-ru", whisper)]
            }
            RoutedIntent::Bluetooth(enable) => {
                control_bluetooth(enable);
                reset_visual_to_clock();
                Vec::new()
            }
            RoutedIntent::SpeakTime => vec![AtriMessage::speak(local_time_ru(), "ru-ru", whisper)],
            RoutedIntent::SetTimer(secs) => {
                let cancel = Arc::new(AtomicBool::new(false));
                self.timer_cancel = Arc::clone(&cancel);
                let now_ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let _ = std::fs::create_dir_all("/var/run/atrios");
                let timers_json = format!(
                    r#"[{{"id":1,"fire_at":{},"total_secs":{},"label":"Таймер"}}]"#,
                    now_ts + secs as i64,
                    secs
                );
                let _ = std::fs::write("/var/run/atrios/timers.json", timers_json);
                let disp_json = format!(
                    r#"{{"timer_id":1,"until":{},"pinned":false}}"#,
                    now_ts + 8
                );
                let _ = std::fs::write("/var/run/atrios/timer_display.json", disp_json);
                let _ = Command::new("/usr/lib/atrios/light")
                    .args(["screen", "timer_set", &secs.to_string()])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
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
                        let _ = tx.emit(AtriMessage::speak("Таймер завершён!", "ru-ru", false));
                    }
                });
                let reply = if secs < 60 {
                    format!("Ставлю таймер на {} секунд", secs)
                } else {
                    format!("Ставлю таймер на {} минут", secs / 60)
                };
                vec![AtriMessage::speak(reply, "ru-ru", whisper)]
            }
            RoutedIntent::SetAlarm { hour, minute } => {
                let mut alarms = load_alarms();
                alarms.retain(|a| !(a.hour == hour && a.minute == minute));
                alarms.push(AlarmEntry { hour, minute, last_fired_day: 0 });
                save_alarms(&alarms);
                vec![AtriMessage::speak(format!("Будильник установлен на {:02}:{:02}", hour, minute), "ru-ru", whisper)]
            }
            RoutedIntent::ListAlarms => {
                let alarms = load_alarms();
                let reply = if alarms.is_empty() {
                    "Активных будильников нет.".to_string()
                } else {
                    let list = alarms.iter().map(|a| format!("{:02}:{:02}", a.hour, a.minute)).collect::<Vec<_>>().join(", ");
                    format!("Будильники установлены на: {list}.")
                };
                vec![AtriMessage::speak(reply, "ru-ru", whisper)]
            }
            RoutedIntent::CancelAlarm => {
                self.alarm_cancel.store(true, Ordering::SeqCst);
                save_alarms(&[]);
                vec![AtriMessage::speak("Будильники отменены.", "ru-ru", whisper)]
            }
            RoutedIntent::SpeakStatic(s) => vec![AtriMessage::speak(s, "ru-ru", whisper)],
            RoutedIntent::Fallback => {
                if quick {
                    Vec::new()
                } else {
                    vec![AtriMessage::new(
                        MSG_PERSONA_QUERY,
                        serde_json::json!({
                            "utterance": utterance,
                            "lang": "ru-ru",
                            "whisper": whisper,
                            "speaker_id": speaker_id,
                            "speaker_name": speaker_name,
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
    let alarm_cancel = Arc::new(AtomicBool::new(false));
    let alarm_tx = sender.clone();
    let alarm_cancel_bg = Arc::clone(&alarm_cancel);
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(15));
        let (h, m, day) = local_hm_and_day();
        let mut alarms = load_alarms();
        let mut fired = None;
        for a in &mut alarms {
            if a.hour == h && a.minute == m && a.last_fired_day != day {
                a.last_fired_day = day;
                fired = Some((a.hour, a.minute));
            }
        }
        if let Some((fh, fm)) = fired {
            save_alarms(&alarms);
            alarm_cancel_bg.store(false, Ordering::SeqCst);
            control_ymusic("pause");
            stop_internet_radio();
            let _ = alarm_tx.emit(AtriMessage::speak(
                format!("Доброе утро! Сейчас {:02}:{:02}, сработал будильник.", fh, fm),
                "ru-ru",
                false,
            ));
            for _ in 0..6 {
                if alarm_cancel_bg.load(Ordering::SeqCst) {
                    break;
                }
                play_alarm_sound_file();
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
    let plugin = IntentRouterPlugin {
        sender,
        timer_cancel: Arc::new(AtomicBool::new(false)),
        alarm_cancel,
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
        assert_eq!(route_russian_utterance("пауза", true), RoutedIntent::Music("pause"));
        assert_eq!(route_russian_utterance("пауза!", true), RoutedIntent::Music("pause"));
        assert_eq!(route_russian_utterance("на паузу", true), RoutedIntent::Music("pause"));
        assert_eq!(route_russian_utterance("поставь музыку на паузу", false), RoutedIntent::Music("pause"));
        assert_eq!(route_russian_utterance("останови музыку", false), RoutedIntent::Music("pause"));
        assert_eq!(
            route_russian_utterance("включи интернет радио рекорд", false),
            RoutedIntent::Radio {
                id: "ru_record",
                name: "Radio Record",
                url: "https://radiorecord.hostingradio.ru/rr_main96.aacp",
            }
        );
        assert_eq!(
            route_russian_utterance("включи интернет-радио европа плюс", false),
            RoutedIntent::Radio {
                id: "ru_europa_plus",
                name: "Европа Плюс",
                url: "http://ep256.hostingradio.ru:8052/europaplus256.mp3",
            }
        );
        assert_eq!(
            route_russian_utterance("интернет радио", false),
            RoutedIntent::Radio {
                id: BUILTIN_RADIO_PRESETS[0].id,
                name: BUILTIN_RADIO_PRESETS[0].name,
                url: BUILTIN_RADIO_PRESETS[0].url,
            }
        );
        assert_eq!(route_russian_utterance("привет", false), RoutedIntent::Fallback);
        assert!(matches!(route_russian_utterance("включи радио", false), RoutedIntent::Radio { .. }));
        assert!(matches!(route_russian_utterance("включи мне радио", false), RoutedIntent::Radio { .. }));
        assert!(matches!(route_russian_utterance("сто два эфэм", false), RoutedIntent::Radio { id: "ru_humor_fm", .. }));
        assert_eq!(route_russian_utterance("включи мою волну", false), RoutedIntent::Music("wave"));
        assert_eq!(route_russian_utterance("включи твою волну", false), RoutedIntent::Music("wave"));
        assert_eq!(route_russian_utterance("включи волну", false), RoutedIntent::Music("wave"));
        assert_eq!(route_russian_utterance("выключи радио", false), RoutedIntent::StopRadio);
        assert_eq!(route_russian_utterance("поставь будильник на 7 30", false), RoutedIntent::SetAlarm { hour: 7, minute: 30 });
        assert_eq!(route_russian_utterance("какие будильники", false), RoutedIntent::ListAlarms);
        assert_eq!(route_russian_utterance("отмени будильник", false), RoutedIntent::CancelAlarm);
        assert_eq!(route_russian_utterance("поставь лайк", false), RoutedIntent::Music("like"));
        assert_eq!(route_russian_utterance("добавь в любимые", false), RoutedIntent::Music("like"));
        assert_eq!(route_russian_utterance("поставь дизлайк", false), RoutedIntent::Music("dislike"));
        assert_eq!(route_russian_utterance("убери лайк", false), RoutedIntent::Music("dislike"));
        assert_eq!(route_russian_utterance("повтори трек", false), RoutedIntent::Music("repeat"));
    }
}
