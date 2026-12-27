use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::bt_control::alarms_json_at;

use crate::json::{obj, Json};

pub(crate) const ALARMS_FILE: &str = "/var/lib/atrios/alarms.json";
const ALERT_SOUNDS_FILE: &str = "/var/lib/atrios/alert_sounds.json";
const SOUNDS_DIR: &str = "/usr/share/atrios/sounds";
const ALERT_SOUND_CATALOG: &[(&str, &str)] = &[
    ("sunrise_chimes", "Sunrise Chimes"),
    ("atri_aurora", "Atri Aurora"),
    ("gentle_marimba", "Gentle Marimba"),
    ("crystal_pulse", "Crystal Pulse"),
    ("morning_bells", "Morning Bells"),
];

pub(crate) fn read_alert_sounds() -> (String, String) {
    let parsed = fs::read_to_string(ALERT_SOUNDS_FILE)
        .ok()
        .and_then(|s| Json::parse(&s).ok());
    let alarm = parsed
        .as_ref()
        .and_then(|j| j.get_str("alarm"))
        .filter(|id| ALERT_SOUND_CATALOG.iter().any(|(k, _)| k == id))
        .unwrap_or("sunrise_chimes")
        .to_string();
    let timer = parsed
        .as_ref()
        .and_then(|j| j.get_str("timer"))
        .filter(|id| ALERT_SOUND_CATALOG.iter().any(|(k, _)| k == id))
        .unwrap_or("crystal_pulse")
        .to_string();
    (alarm, timer)
}

pub(crate) fn alert_sounds_payload() -> Json {
    let (alarm, timer) = read_alert_sounds();
    let list: Vec<Json> = ALERT_SOUND_CATALOG
        .iter()
        .map(|(id, name)| {
            obj(vec![
                ("id", Json::Str((*id).into())),
                ("name", Json::Str((*name).into())),
            ])
        })
        .collect();
    obj(vec![
        ("type", Json::Str("alert_sounds".into())),
        ("success", Json::Bool(true)),
        ("alarm_sound", Json::Str(alarm)),
        ("timer_sound", Json::Str(timer)),
        ("sounds", Json::Arr(list)),
    ])
}

pub(crate) fn set_alert_sound_cmd(map: &BTreeMap<String, Json>) -> Result<Json, String> {
    let target = map.get("target").and_then(Json::as_str).unwrap_or("");
    let sound = map.get("sound").and_then(Json::as_str).unwrap_or("");
    if !matches!(target, "alarm" | "timer") {
        return Err("target must be alarm or timer".into());
    }
    if !ALERT_SOUND_CATALOG.iter().any(|(k, _)| *k == sound) {
        return Err("Unknown alert sound id".into());
    }
    let (mut alarm, mut timer) = read_alert_sounds();
    if target == "alarm" {
        alarm = sound.to_string();
    } else {
        timer = sound.to_string();
    }
    let _ = fs::create_dir_all("/var/lib/atrios");
    let data = obj(vec![
        ("alarm", Json::Str(alarm)),
        ("timer", Json::Str(timer)),
    ])
    .to_string_compact();
    let _ = fs::write(ALERT_SOUNDS_FILE, format!("{data}\n"));
    Ok(alert_sounds_payload())
}

pub(crate) fn preview_alert_sound_cmd(map: &BTreeMap<String, Json>) -> Result<Json, String> {
    let sound = map.get("sound").and_then(Json::as_str).unwrap_or("sunrise_chimes");
    if !ALERT_SOUND_CATALOG.iter().any(|(k, _)| *k == sound) {
        return Err("Unknown alert sound id".into());
    }
    let path = format!("{SOUNDS_DIR}/{sound}.wav");
    if !Path::new(&path).is_file() {
        return Err("Sound file is not installed on the speaker".into());
    }
    let _ = Command::new("/usr/bin/pkill")
        .args(["-f", "aplay -q -D default /usr/share/atrios/sounds/"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("/usr/bin/aplay")
        .args(["-q", "-D", "default", &path])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    Ok(obj(vec![
        ("type", Json::Str("alert_sound_preview".into())),
        ("success", Json::Bool(true)),
        ("sound", Json::Str(sound.into())),
    ]))
}


pub(crate) fn spawn_alarm_watcher() {
    thread::spawn(|| {
        let mut last_fired_key = String::new();
        loop {
            thread::sleep(Duration::from_secs(2));
            let now_hm = Command::new("/bin/date")
                .arg("+%Y-%m-%d %H:%M")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().to_string())
                .unwrap_or_default();
            let parts: Vec<&str> = now_hm.split_whitespace().collect();
            if parts.len() != 2 {
                continue;
            }
            let hm: Vec<&str> = parts[1].split(':').collect();
            if hm.len() != 2 {
                continue;
            }
            let (Ok(cur_h), Ok(cur_m)) = (hm[0].parse::<i64>(), hm[1].parse::<i64>()) else {
                continue;
            };
            if last_fired_key == now_hm {
                continue;
            }
            let alarms = alarms_json_at(Path::new(ALARMS_FILE));
            let matched = alarms.iter().any(|a| {
                a.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false)
                    && a.get("hour").and_then(|v| v.as_i64()) == Some(cur_h)
                    && a.get("minute").and_then(|v| v.as_i64()) == Some(cur_m)
            });
            if !matched {
                continue;
            }
            last_fired_key = now_hm.clone();
            let (alarm_sound, _) = read_alert_sounds();
            let wav = format!("{SOUNDS_DIR}/{alarm_sound}.wav");
            if !Path::new(&wav).is_file() {
                continue;
            }
            eprintln!("[bt-control] Alarm ringing at {now_hm} with melody {alarm_sound}");
            let _ = Command::new("/usr/lib/atrios/light")
                .args(["ring", "violet_thinking", "60"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(60) {
                if Path::new("/var/run/atrios/assistant_button").exists() {
                    let _ = fs::remove_file("/var/run/atrios/assistant_button");
                    break;
                }
                let mut child = match Command::new("/usr/bin/aplay")
                    .args(["-q", "-D", "default", &wav])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    Ok(c) => c,
                    Err(_) => break,
                };
                let mut stopped = false;
                loop {
                    if Path::new("/var/run/atrios/assistant_button").exists() {
                        let _ = fs::remove_file("/var/run/atrios/assistant_button");
                        let _ = child.kill();
                        let _ = child.wait();
                        stopped = true;
                        break;
                    }
                    match child.try_wait() {
                        Ok(Some(_)) | Err(_) => break,
                        Ok(None) => thread::sleep(Duration::from_millis(120)),
                    }
                }
                if stopped {
                    break;
                }
                thread::sleep(Duration::from_millis(400));
            }
            let _ = Command::new("/usr/bin/pkill")
                .args(["-f", "light ring"])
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
        }
    });
}

