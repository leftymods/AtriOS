use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::os::raw::{c_int, c_void};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::json::{obj, Json};
use crate::light::SCREEN_MODE_FILE;
use crate::status::{active_error, errors_json_value};
use crate::sys::{
    accept, atomic_write_bytes, bind, close, format_local, listen, now_unix_i64, recv, reboot,
    send, setsockopt, socket, sync, tzset, uname_strings, SockAddrRc, Timeval,
    AF_BLUETOOTH, BTPROTO_RFCOMM, BT_SECURITY, RB_AUTOBOOT, SOCK_STREAM, SOL_BLUETOOTH, SOL_SOCKET,
    SO_RCVTIMEO, SO_REUSEADDR,
};

const RFCOMM_PORT: u8 = 1;
const MAX_CLIENTS: usize = 4;
const MAX_LINE_BYTES: usize = 8192;
const IDLE_TIMEOUT_SECS: u64 = 300;
const VOLUME_FILE: &str = "/var/lib/atrios/volume";
const PRE_MUTE_VOLUME_FILE: &str = "/var/lib/atrios/volume-before-mute";
const BT_PAIRED_FILE: &str = "/var/lib/atrios/bt_paired";
const SETUP_DONE_FILE: &str = "/var/lib/atrios/setup_done";
const BT_PAIR_UNTIL_FILE: &str = "/var/run/atrios-bt-pair-until";
const BUTTONS_STATE_FILE: &str = "/var/run/atrios/buttons.json";
const TIMERS_FILE: &str = "/var/run/atrios/timers.json";
const ALARMS_FILE: &str = "/var/lib/atrios/alarms.json";
const ALERT_SOUNDS_FILE: &str = "/var/lib/atrios/alert_sounds.json";
const SOUNDS_DIR: &str = "/usr/share/atrios/sounds";
const ALERT_SOUND_CATALOG: &[(&str, &str)] = &[
    ("sunrise_chimes", "Sunrise Chimes"),
    ("atri_aurora", "Atri Aurora"),
    ("gentle_marimba", "Gentle Marimba"),
    ("crystal_pulse", "Crystal Pulse"),
    ("morning_bells", "Morning Bells"),
];
const BT_ACTIVE_FILE: &str = "/var/run/atrios/bt_active";
const DEVICE_FILE: &str = "/etc/atrios-device";
const ROOM_FILE: &str = "/var/lib/atrios/room";

static CLIENT_COUNT: Mutex<usize> = Mutex::new(0);
static BT_VISIBILITY_LOCK: Mutex<()> = Mutex::new(());
static SCREEN_GEN: AtomicU64 = AtomicU64::new(0);
static SCREEN_LOCK: Mutex<()> = Mutex::new(());
static E2EE_USED_IVS: OnceLock<Mutex<HashMap<String, Vec<[u8; 12]>>>> = OnceLock::new();
fn e2ee_used_ivs() -> &'static Mutex<HashMap<String, Vec<[u8; 12]>>> {
    E2EE_USED_IVS.get_or_init(|| Mutex::new(HashMap::new()))
}
fn new_e2ee_connection_id() -> Result<String, String> {
    let mut id = [0u8; 16];
    crate::e2ee::random_bytes(&mut id)?;
    Ok(crate::sys::hex_lower(&id))
}
struct E2eeSessionCleanup(String);
impl Drop for E2eeSessionCleanup {
    fn drop(&mut self) {
        if let Ok(mut used) = e2ee_used_ivs().lock() { used.remove(&self.0); }
        let _ = fs::remove_file(format!("/var/run/atrios/term_e2ee-{}.key", self.0));
    }
}

fn read_device_meta() -> (String, String, String, String, String) {
    let mut name = "AtriStation Max".to_string();
    let mut codename = "yndxsttion53".to_string();
    let mut rev = "rev1.0".to_string();
    let mut os_name = "AtriOS Nebula".to_string();
    let mut fw = "1.0".to_string();

    if let Ok(txt) = fs::read_to_string(DEVICE_FILE) {
        for line in txt.lines().map(str::trim) {
            if let Some(v) = line.strip_prefix("DEVICE_NAME=") {
                let c = v.trim().trim_matches('"').trim_matches('\'');
                if !c.is_empty() { name = c.into(); }
            } else if let Some(v) = line.strip_prefix("DEVICE_CODENAME=") {
                let c = v.trim().trim_matches('"').trim_matches('\'');
                if !c.is_empty() { codename = c.into(); }
            } else if let Some(v) = line.strip_prefix("DEVICE_REV=") {
                let c = v.trim().trim_matches('"').trim_matches('\'');
                if !c.is_empty() { rev = c.into(); }
            }
        }
    }
    if let Ok(txt) = fs::read_to_string("/etc/os-release") {
        for line in txt.lines().map(str::trim) {
            if let Some(v) = line.strip_prefix("PRETTY_NAME=") {
                let c = v.trim().trim_matches('"').trim_matches('\'');
                if !c.is_empty() { os_name = c.into(); }
            } else if let Some(v) = line.strip_prefix("VERSION=") {
                let c = v.trim().trim_matches('"').trim_matches('\'');
                if !c.is_empty() { fw = c.into(); }
            }
        }
    }
    if let Ok(v) = fs::read_to_string("/etc/atrios-version") {
        let t = v.trim();
        if !t.is_empty() {
            fw = t.into();
        }
    }
    (name, codename, rev, os_name, fw)
}

fn get_lux() -> Option<i64> {
    let raw = crate::light::read_sensor_lux()?;
    Some((raw / 0.2) as i64)
}

fn is_mac(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    parts.len() == 6 && parts.iter().all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

struct BtPrivacy {
    available: bool,
    discoverable: bool,
    hidden: bool,
    paired_devices: Vec<String>,
    pair_remaining_sec: i64,
}

fn get_bt_privacy() -> BtPrivacy {
    let mut paired = Vec::new();
    if let Ok(txt) = fs::read_to_string(BT_PAIRED_FILE) {
        for line in txt.lines() {
            let mac = line.trim();
            if is_mac(mac) {
                paired.push(mac.to_ascii_uppercase());
            }
        }
    }
    let mut pair_remaining = 0i64;
    if let Ok(txt) = fs::read_to_string(BT_PAIR_UNTIL_FILE) {
        if let Ok(until) = txt.trim().parse::<i64>() {
            let rem = until - now_unix_i64();
            if rem > 0 {
                pair_remaining = rem;
            }
        }
    }
    let controller = Command::new("hciconfig").arg("hci0").output().ok()
        .filter(|out| out.status.success());
    let discoverable = controller.as_ref()
        .is_some_and(|out| String::from_utf8_lossy(&out.stdout).split_whitespace().any(|flag| flag == "ISCAN"));
    let available = controller.as_ref()
        .is_some_and(|out| String::from_utf8_lossy(&out.stdout).split_whitespace().any(|flag| flag == "UP"));
    BtPrivacy {
        available,
        discoverable,
        hidden: available && !discoverable,
        paired_devices: paired,
        pair_remaining_sec: if discoverable { pair_remaining } else { 0 },
    }
}

fn write_bt_privacy(fields: &mut std::collections::BTreeMap<String, Json>) {
    let state = get_bt_privacy();
    fields.extend([
        ("available".into(), Json::Bool(state.available)),
        ("discoverable".into(), Json::Bool(state.discoverable)),
        ("hidden".into(), Json::Bool(state.hidden)),
        ("pair_remaining_sec".into(), Json::Num(state.pair_remaining_sec as f64)),
        ("paired_devices".into(), Json::Arr(state.paired_devices.into_iter().map(Json::Str).collect())),
    ]);
}

fn set_bt_visibility(action: &str, duration: Option<i64>) -> Result<Json, String> {
    let _lock = BT_VISIBILITY_LOCK.lock().map_err(|_| "Bluetooth is busy")?;
    let mut cmd = Command::new("/usr/lib/atrios/wireless");
    cmd.args(["bt", action]);
    if let Some(seconds) = duration {
        cmd.arg(seconds.to_string());
    }
    let output = cmd.output().map_err(|_| "Не удалось запустить управление Bluetooth")?;
    if !output.status.success() {
        return Err(if action == "hide" { "Колонка не смогла скрыться из поиска Bluetooth" }
            else { "Не удалось открыть окно сопряжения Bluetooth" }.into());
    }
    Ok(build_status_payload())
}

fn get_cpu_temp() -> f64 {
    fs::read_to_string("/sys/class/thermal/thermal_zone0/temp")
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .map(|v| (v / 100.0).round() / 10.0)
        .unwrap_or(0.0)
}

fn get_uptime_sec() -> i64 {
    fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|v| v as i64)
        .unwrap_or(0)
}

fn get_mem_info() -> (i64, i64, i64) {
    let mut total = 0i64;
    let mut free = 0i64;
    if let Ok(txt) = fs::read_to_string("/proc/meminfo") {
        for line in txt.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                if let Some(kb) = rest.split_whitespace().next().and_then(|s| s.parse::<i64>().ok()) {
                    total = kb / 1024;
                }
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                if let Some(kb) = rest.split_whitespace().next().and_then(|s| s.parse::<i64>().ok()) {
                    free = kb / 1024;
                }
            }
        }
        return (total, free, (total - free).max(0));
    }
    (2048, 1800, 248)
}

fn get_wifi_info() -> (String, String, bool) {
    let mut ip = String::new();
    let mut ssid = String::new();
    if let Ok(out) = Command::new("ip").args(["-4", "addr", "show", "wlan0"]).output() {
        for line in String::from_utf8_lossy(&out.stdout).lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix("inet ") {
                if let Some(addr) = rest.split_whitespace().next() {
                    ip = addr.split('/').next().unwrap_or("").into();
                    break;
                }
            }
        }
    }
    if let Ok(out) = Command::new("iw").args(["dev", "wlan0", "link"]).output() {
        for line in String::from_utf8_lossy(&out.stdout).lines().map(str::trim) {
            if let Some(rest) = line.strip_prefix("SSID:") {
                ssid = rest.trim().into();
                break;
            }
        }
    }
    let connected = !ip.is_empty();
    (ip, ssid, connected)
}

pub(crate) fn get_current_volume() -> i32 {
    fs::read_to_string(VOLUME_FILE)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .map(|v| v.clamp(0, 100))
        .unwrap_or(60)
}

fn sync_volume_alsa(pct: i32, touch_switches: bool) {
    use std::io::Write;
    let pct = pct.clamp(0, 100);
    let raw = if pct == 0 { 0 } else { crate::rotaryd::volume_to_raw(pct, crate::rotaryd::SPEAKER_MAX_RAW) };
    let raw_wfr = if pct == 0 { 0 } else { crate::rotaryd::woofer_volume_to_raw(pct, crate::rotaryd::SPEAKER_MAX_RAW) };
    let raw_hp = if pct == 0 { 0 } else { crate::rotaryd::volume_to_raw(pct, 191) };
    let script = if touch_switches {
        let sw = if pct == 0 { 0 } else { 1 };
        let msw = if pct == 0 { 0 } else { 3 };
        let spk_mute = if pct == 0 { 1 } else { 0 };
        format!(
            "cset name='Woofer Master Playback Volume' {raw_wfr}\n\
             cset name='Tweeters Master Playback Volume' {raw}\n\
             cset name='Headphone DAC Playback Volume' {raw_hp}\n\
             cset name='Woofer Master Playback Switch' {msw}\n\
             cset name='Tweeters Master Playback Switch' {msw}\n\
             cset name='Woofer Ch1 Playback Switch' {sw}\n\
             cset name='Woofer Ch2 Playback Switch' {sw}\n\
             cset name='Tweeters Ch1 Playback Switch' {sw}\n\
             cset name='Tweeters Ch2 Playback Switch' {sw}\n\
             cset name='Headphone Headphone Switch' {sw}\n\
             cset name='SPK mute' {spk_mute}\n"
        )
    } else {
        format!(
            "cset name='Woofer Master Playback Volume' {raw_wfr}\n\
             cset name='Tweeters Master Playback Volume' {raw}\n\
             cset name='Headphone DAC Playback Volume' {raw_hp}\n"
        )
    };
    if let Ok(mut child) = Command::new("amixer")
        .args(["-q", "-c", "AMLAUGESOUND", "-s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(script.as_bytes());
        }
        let _ = child.wait();
    }
}

pub(crate) fn set_system_volume(pct: i32) {
    use std::sync::{Condvar, Mutex, OnceLock};
    static VOL_SIGNAL: OnceLock<(Mutex<(i32, u64)>, Condvar)> = OnceLock::new();
    static ALSA_SIGNAL: OnceLock<(Mutex<(i32, bool, u64)>, Condvar)> = OnceLock::new();
    static WORKER_INIT: OnceLock<()> = OnceLock::new();

    let pct = pct.clamp(0, 100);
    let _ = atomic_write_bytes(Path::new(VOLUME_FILE), format!("{pct}\n").as_bytes(), 0o644, false);

    let vol_sig = VOL_SIGNAL.get_or_init(|| (Mutex::new((-1, 0)), Condvar::new()));
    let alsa_sig = ALSA_SIGNAL.get_or_init(|| (Mutex::new((-1, true, 0)), Condvar::new()));

    WORKER_INIT.get_or_init(|| {
        // Fast I2C ramp thread: applies smooth hardware fade in <20ms with zero amixer delay!
        thread::spawn(move || {
            let (lock, cv) = vol_sig;
            let (alock, acv) = alsa_sig;
            let mut last_applied = -1i32;
            let mut seen_seq = 0u64;
            loop {
                let target = {
                    let mut g = lock.lock().unwrap();
                    while g.1 == seen_seq {
                        g = cv.wait(g).unwrap();
                    }
                    seen_seq = g.1;
                    g.0
                };
                if target >= 0 && target != last_applied {
                    let touch_switches = last_applied <= 0 || target == 0;
                    crate::rotaryd::apply_volume_i2c_smooth(target, touch_switches);
                    last_applied = target;
                    let mut ag = alock.lock().unwrap();
                    ag.0 = target;
                    ag.1 = ag.1 || touch_switches;
                    ag.2 = ag.2.wrapping_add(1);
                    acv.notify_one();
                }
            }
        });
        // Decoupled ALSA sync thread: keeps mixer controls in sync without ever stalling I2C fades
        thread::spawn(move || {
            let (alock, acv) = alsa_sig;
            let mut seen_seq = 0u64;
            loop {
                let (target, touch_switches) = {
                    let mut g = alock.lock().unwrap();
                    while g.2 == seen_seq {
                        g = acv.wait(g).unwrap();
                    }
                    seen_seq = g.2;
                    let ts = g.1;
                    g.1 = false;
                    (g.0, ts)
                };
                if target >= 0 {
                    sync_volume_alsa(target, touch_switches);
                }
            }
        });
    });

    let (lock, cv) = vol_sig;
    {
        let mut g = lock.lock().unwrap();
        g.0 = pct;
        g.1 = g.1.wrapping_add(1);
    }
    cv.notify_one();
}

pub(crate) fn valid_timezone_name(tz: &str) -> bool {
    !tz.is_empty()
        && tz.len() <= 64
        && !tz.starts_with('/')
        && !tz.ends_with('/')
        && !tz.contains("..")
        && tz
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'+'))
}

pub(crate) fn timers_json_at(path: &Path, now: i64) -> Vec<Json> {
    let mut out = Vec::new();
    let Ok(txt) = fs::read_to_string(path) else {
        return out;
    };
    let Ok(Json::Arr(arr)) = Json::parse(&txt) else {
        return out;
    };
    for item in arr {
        let id = item.get("id").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
        let fire_at = item.get("fire_at").and_then(|v| v.as_i64()).unwrap_or(0);
        let total_secs = item.get("total_secs").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
        if fire_at > now {
            let remaining = (fire_at - now).max(0);
            out.push(obj(vec![
                ("id", Json::Num(id as f64)),
                ("fire_at", Json::Num(fire_at as f64)),
                ("total_secs", Json::Num(total_secs as f64)),
                ("remaining_secs", Json::Num(remaining as f64)),
            ]));
        }
    }
    out
}

pub(crate) fn save_timers_at(path: &Path, timers: &[Json]) {
    let clean: Vec<Json> = timers
        .iter()
        .map(|t| {
            obj(vec![
                ("id", Json::Num(t.get("id").and_then(|v| v.as_f64()).unwrap_or(0.0))),
                ("fire_at", Json::Num(t.get("fire_at").and_then(|v| v.as_f64()).unwrap_or(0.0))),
                ("total_secs", Json::Num(t.get("total_secs").and_then(|v| v.as_f64()).unwrap_or(0.0))),
            ])
        })
        .collect();
    if let Some(p) = path.parent() {
        let _ = fs::create_dir_all(p);
    }
    let body = Json::Arr(clean).to_string_pretty();
    let _ = atomic_write_bytes(path, body.as_bytes(), 0o644, false);
}

pub(crate) fn alarms_json_at(path: &Path) -> Vec<Json> {
    let mut out = Vec::new();
    let Ok(txt) = fs::read_to_string(path) else {
        return out;
    };
    let Ok(Json::Arr(arr)) = Json::parse(&txt) else {
        return out;
    };
    for item in arr {
        let id = item.get("id").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
        let hour = item.get("hour").and_then(|v| v.as_i64()).unwrap_or(-1);
        let minute = item.get("minute").and_then(|v| v.as_i64()).unwrap_or(-1);
        let enabled = item.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
        if (0..=23).contains(&hour) && (0..=59).contains(&minute) {
            out.push(obj(vec![
                ("id", Json::Num(id as f64)),
                ("hour", Json::Num(hour as f64)),
                ("minute", Json::Num(minute as f64)),
                ("enabled", Json::Bool(enabled)),
            ]));
        }
    }
    out
}

pub(crate) fn save_alarms_at(path: &Path, alarms: &[Json]) {
    let clean: Vec<Json> = alarms
        .iter()
        .map(|a| {
            obj(vec![
                ("id", Json::Num(a.get("id").and_then(|v| v.as_f64()).unwrap_or(0.0))),
                ("hour", Json::Num(a.get("hour").and_then(|v| v.as_f64()).unwrap_or(0.0))),
                ("minute", Json::Num(a.get("minute").and_then(|v| v.as_f64()).unwrap_or(0.0))),
                ("enabled", Json::Bool(a.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true))),
                ("last_fired_day", Json::Num(0.0)),
            ])
        })
        .collect();
    if let Some(p) = path.parent() {
        let _ = fs::create_dir_all(p);
    }
    let body = Json::Arr(clean).to_string_pretty();
    let _ = atomic_write_bytes(path, body.as_bytes(), 0o644, true);
}

fn spawn_ota_bg(subcmd: &str, extra_args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new("/usr/lib/atrios/ota");
    cmd.arg(subcmd);
    for a in extra_args {
        cmd.arg(a);
    }
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to start OTA {subcmd}: {e}"))
}

fn get_buttons_state() -> (bool, bool) {
    if let Ok(txt) = fs::read_to_string(BUTTONS_STATE_FILE) {
        if let Ok(j) = Json::parse(&txt) {
            let ap = j.get("action_pressed").and_then(|v| v.as_bool()).unwrap_or(false);
            let mm = j.get("mic_muted").and_then(|v| v.as_bool()).unwrap_or(false);
            return (ap, mm);
        }
    }
    (false, false)
}

#[cfg(not(atrios_no_display))]
use crate::screend::get_screen_mode;

#[cfg(atrios_no_display)]
fn get_screen_mode() -> String {
    "clock".into()
}

fn get_ring_mode() -> String {
    fs::read_to_string("/var/run/atrios/ring_mode")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "rainbow".into())
}

fn set_screen_mode(mode: &str) {
    let _ = fs::create_dir_all("/var/run/atrios");
    let _ = fs::write(SCREEN_MODE_FILE, mode);
}

fn read_eq_info() -> Json {
    if let Ok(txt) = fs::read_to_string("/var/lib/atrios/eq.json") {
        if let Ok(j) = Json::parse(&txt) {
            return j;
        }
    }
    obj(vec![
        ("enabled", Json::Bool(false)),
        ("preset", Json::Str("flat".into())),
        ("bands", Json::Arr(vec![Json::Num(0.0), Json::Num(0.0), Json::Num(0.0), Json::Num(0.0), Json::Num(0.0)])),
    ])
}

fn read_vqe_info() -> Json {
    let path = "/var/run/atrios/aec_vqe.json";
    if let Ok(txt) = fs::read_to_string(path) {
        if let Ok(Json::Obj(mut fields)) = Json::parse(&txt) {
            let age = fs::metadata(path).and_then(|meta| meta.modified()).ok()
                .and_then(|ts| ts.elapsed().ok());
            if let Some(age) = age {
                fields.insert("sample_age_ms".into(), Json::Num(age.as_millis() as f64));
            }
            return Json::Obj(fields);
        }
    }
    obj(vec![
        ("erle_db", Json::Num(0.0)),
        ("snr_db", Json::Num(0.0)),
        ("lag_ms", Json::Num(0.0)),
        ("best_mic", Json::Num(0.0)),
        ("barge_in", Json::Bool(false)),
        ("ref_active", Json::Bool(false)),
    ])
}

fn build_status_payload() -> Json {
    let vol = get_current_volume();
    let (dev_name, codename, rev, os_name, fw_ver) = read_device_meta();
    unsafe { tzset() };
    let tz_name = fs::canonicalize("/etc/localtime")
        .ok()
        .and_then(|p| {
            let s = p.to_string_lossy().into_owned();
            s.split("zoneinfo/").nth(1).map(|x| x.to_string())
        })
        .unwrap_or_else(|| "UTC".into());
    let (kver, arch) = uname_strings();
    let (mem_tot, mem_free, mem_used) = get_mem_info();
    let (ip, ssid, wifi_conn) = get_wifi_info();
    let (ap, mm) = get_buttons_state();
    let bt_spk = crate::light::is_bt_active();
    let mut bt = std::collections::BTreeMap::from([
        ("adapter".into(), Json::Str("hci0".into())),
        ("name".into(), Json::Str(dev_name.clone())),
        ("transport".into(), Json::Str("RFCOMM SPP (Channel 1)".into())),
        ("is_speaker_mode".into(), Json::Bool(bt_spk)),
    ]);
    write_bt_privacy(&mut bt);

    obj(vec![
        ("errors", errors_json_value()),
        ("type", Json::Str("status".into())),
        (
            "device",
            obj(vec![
                ("model", Json::Str(dev_name.clone())),
                ("codename", Json::Str(codename)),
                ("rev", Json::Str(rev)),
                ("soc", Json::Str("Amlogic S905X3 (SM1) quad Cortex-A55".into())),
                ("arch", Json::Str(arch)),
                ("os", Json::Str(os_name)),
                ("fw_version", Json::Str(fw_ver)),
                ("kernel", Json::Str(kver)),
                ("uptime_seconds", Json::Num(get_uptime_sec() as f64)),
                ("local_time", Json::Str(format_local("%Y-%m-%d %H:%M:%S %Z", None))),
                ("timezone", Json::Str(tz_name)),
                ("cpu_temperature", Json::Num(get_cpu_temp())),
                ("lux", get_lux().map(|v| Json::Num(v as f64)).unwrap_or(Json::Null)),
                (
                    "memory",
                    obj(vec![
                        ("total_mb", Json::Num(mem_tot as f64)),
                        ("free_mb", Json::Num(mem_free as f64)),
                        ("used_mb", Json::Num(mem_used as f64)),
                    ]),
                ),
            ]),
        ),
        (
            "audio",
            obj(vec![
                ("volume", Json::Num(vol as f64)),
                ("mute", Json::Bool(vol == 0)),
                ("card", Json::Str("AML-AUGESOUND".into())),
                ("speakers", Json::Str("Silergy SY6045S (Woofer 30W + Tweeters 2x10W, 20V PVDD)".into())),
            ]),
        ),
        (
            "wifi",
            obj(vec![
                ("ip", Json::Str(ip)),
                ("ssid", Json::Str(ssid)),
                ("connected", Json::Bool(wifi_conn)),
            ]),
        ),
        (
            "buttons",
            obj(vec![("action_pressed", Json::Bool(ap)), ("mic_muted", Json::Bool(mm))]),
        ),
        ("screen_mode", Json::Str(get_screen_mode())),
        ("ring_mode", Json::Str(get_ring_mode())),
        ("music_quality", Json::Str(crate::ymusic::music_quality().into())),
        ("room", Json::Str(fs::read_to_string(ROOM_FILE).unwrap_or_default().trim().to_string())),
        ("weather", crate::weather::settings()),
        ("vqe", read_vqe_info()),
        ("eq", read_eq_info()),
        ("ota", crate::ota::read_ota_status_json()),
        ("ymusic", crate::ymusic::read_status_json()),
        ("bluetooth", Json::Obj(bt)),
    ])
}

fn send_json_line(fd: c_int, j: &Json) -> bool {
    let pkt = format!("{}\n", j.to_string_compact());
    let data = pkt.as_bytes();
    let mut off = 0;
    while off < data.len() {
        let n = unsafe { send(fd, data[off..].as_ptr() as *const c_void, data.len() - off, 0) };
        if n <= 0 {
            return false;
        }
        off += n as usize;
    }
    true
}

pub(crate) fn process_command(cmd_obj: &Json) -> Result<Json, String> {
    process_command_for_connection(cmd_obj, None)
}
fn collect_limited_output(
    mut child: std::process::Child,
    limit: usize,
) -> Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>), String> {
    use std::io::Read;
    fn drain<R: Read>(mut reader: R, limit: usize) -> std::io::Result<Vec<u8>> {
        let mut kept = Vec::with_capacity(limit.min(4096));
        let mut buf = [0u8; 4096];
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 { break; }
            let remaining = limit.saturating_sub(kept.len());
            kept.extend_from_slice(&buf[..n.min(remaining)]);
        }
        Ok(kept)
    }
    let stdout = child.stdout.take().ok_or("Terminal stdout unavailable")?;
    let stderr = child.stderr.take().ok_or("Terminal stderr unavailable")?;
    let out_reader = thread::spawn(move || drain(stdout, limit));
    let err_reader = thread::spawn(move || drain(stderr, limit));
    let status = child.wait().map_err(|e| format!("Terminal command wait failed: {e}"))?;
    let stdout = out_reader.join().map_err(|_| "Terminal stdout reader failed")?.map_err(|e| e.to_string())?;
    let stderr = err_reader.join().map_err(|_| "Terminal stderr reader failed")?.map_err(|e| e.to_string())?;
    Ok((status, stdout, stderr))
}

fn truncate_utf8(text: &mut String, max_bytes: usize) {
    if text.len() <= max_bytes {
        return;
    }
    let mut end = max_bytes;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
}

const ATRI_PLUGIN_MANAGER: &str = "/usr/lib/atrios/atri-plugin-manager";

fn atri_plugin_manager_ready() -> bool {
    let path = Path::new(ATRI_PLUGIN_MANAGER);
    let Ok(metadata) = fs::symlink_metadata(path) else { return false; };
    metadata.file_type().is_file()
        && metadata.uid() == 0
        && metadata.mode() & 0o022 == 0
        && metadata.mode() & 0o111 != 0
}

fn read_alert_sounds() -> (String, String) {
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

fn alert_sounds_payload() -> Json {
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

fn set_alert_sound_cmd(map: &BTreeMap<String, Json>) -> Result<Json, String> {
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

fn preview_alert_sound_cmd(map: &BTreeMap<String, Json>) -> Result<Json, String> {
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

fn get_atri_plugins() -> Result<Json, String> {
    if !atri_plugin_manager_ready() {
        return Ok(obj(vec![
            ("type", Json::Str("atri_plugins".into())),
            ("available", Json::Bool(false)),
            ("plugins", Json::Arr(Vec::new())),
        ]));
    }
    let output = Command::new(ATRI_PLUGIN_MANAGER)
        .args(["--list", "--json"])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("Could not read the Atri module registry: {error}"))?;
    if !output.status.success() {
        return Err("The Atri module registry is invalid".into());
    }
    if output.stdout.len() > 32 * 1024 {
        return Err("The Atri module list exceeds the response size limit".into());
    }
    let text = std::str::from_utf8(&output.stdout)
        .map_err(|_| "The Atri module list is not valid UTF-8")?;
    let json_line = text
        .lines()
        .rev()
        .map(|l| l.trim())
        .find(|l| l.starts_with('{'))
        .unwrap_or_else(|| text.trim());
    Json::parse(json_line)
}

fn set_atri_plugin(
    command: &BTreeMap<String, Json>,
    connection_id: Option<&str>,
) -> Result<Json, String> {
    let _ = connection_id;
    let id = command.get("id").and_then(Json::as_str).unwrap_or("");
    if id.is_empty() || id.len() > 64
        || !id.as_bytes()[0].is_ascii_alphanumeric()
        || !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.')) {
        return Err("Invalid Atri module id".into());
    }
    let enabled = match command.get("enabled") {
        Some(Json::Bool(value)) => *value,
        _ => return Err("Missing plugin enabled state".into()),
    };
    if !atri_plugin_manager_ready() {
        return Err("Atri module support is not installed on this firmware".into());
    }
    let mapped_id = match id { "ovos-dinkum-listener" => "atri-listener", "ovos-intent-router" => "atri-router", "ovos-persona" => "atri-persona", "ovos-tts-audio" => "atri-tts", other => other };
    let action = if enabled { "--enable" } else { "--disable" };
    let output = Command::new(ATRI_PLUGIN_MANAGER)
        .arg(action)
        .arg(mapped_id)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("Could not update the Atri module: {error}"))?;
    if !output.status.success() {
        return Err("The Atri module could not be changed; it may not be installed".into());
    }
    get_atri_plugins()
}

fn set_atri_plugin_setting(
    command: &BTreeMap<String, Json>,
    connection_id: Option<&str>,
) -> Result<Json, String> {
    let _ = connection_id;
    let id = command.get("id").and_then(Json::as_str).unwrap_or("");
    let key = command.get("key").and_then(Json::as_str).unwrap_or("");
    let val = command.get("value").and_then(Json::as_str).unwrap_or("");
    let valid_tok = |s: &str, max: usize| {
        !s.is_empty()
            && s.len() <= max
            && s.as_bytes()[0].is_ascii_alphanumeric()
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    };
    if !valid_tok(id, 64) || !valid_tok(key, 64) || val.len() > 4096 {
        return Err("Invalid Atri module setting parameters".into());
    }
    // Keep secret settings out of argv, where they would be visible through
    // /proc while the short-lived root manager process is running.
    let mut child = Command::new(ATRI_PLUGIN_MANAGER)
        .args(["--set-setting-stdin", match id { "ovos-dinkum-listener" => "atri-listener", "ovos-intent-router" => "atri-router", "ovos-persona" => "atri-persona", "ovos-tts-audio" => "atri-tts", other => other }, key])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not update Atri module setting: {error}"))?;
    let mut input = child.stdin.take().ok_or("Could not open plugin setting input")?;
    input.write_all(val.as_bytes())
        .map_err(|error| format!("Could not send plugin setting: {error}"))?;
    drop(input);
    let output = child.wait_with_output()
        .map_err(|error| format!("Could not update Atri module setting: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Could not update Atri module setting".into()
        } else {
            stderr
        });
    }
    get_atri_plugins()
}

fn process_command_for_connection(cmd_obj: &Json, connection_id: Option<&str>) -> Result<Json, String> {
    let Some(map) = cmd_obj.as_obj() else {
        return Err("Command must be a JSON object".into());
    };
    let cmd = map
        .get("cmd")
        .or_else(|| map.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    match cmd {
        "get_status" | "status" => Ok(build_status_payload()),
        "get_atri_plugins" | "get_ovos_plugins" => get_atri_plugins(),
        "get_alert_sounds" => Ok(alert_sounds_payload()),
        "set_alert_sound" => set_alert_sound_cmd(map),
        "preview_alert_sound" => preview_alert_sound_cmd(map),
        "set_atri_plugin" | "set_ovos_plugin" => set_atri_plugin(map, connection_id),
        "set_atri_plugin_setting" | "set_ovos_plugin_setting" => set_atri_plugin_setting(map, connection_id),
        "get_relay_info" => {
            let cfg = crate::relay_config::load_config();
            let id_pub = crate::e2ee::ensure_station_identity_pub_b64().unwrap_or_default();
            Ok(obj(vec![
                ("type", Json::Str("relay_info".into())),
                ("device_id", Json::Str(device_relay_id())),
                ("gateway", Json::Str(cfg.server)),
                ("token", Json::Str(cfg.token.clone())),
                ("has_token", Json::Bool(!cfg.token.is_empty())),
                ("e2ee_identity_pub", Json::Str(id_pub)),
            ]))
        }
        "set_relay_config" => {
            let mut cfg = crate::relay_config::load_config();
            if let Some(server) = map.get("gateway").and_then(Json::as_str) {
                cfg.server = server.trim().trim_end_matches('/').to_string();
            }
            if let Some(token) = map.get("token").and_then(Json::as_str) {
                cfg.token = token.trim().to_string();
            }
            if let Some(ca_file) = map.get("ca_file").and_then(Json::as_str) {
                cfg.ca_file = ca_file.trim().to_string();
            }
            crate::relay_config::save_config(&cfg)?;
            Ok(obj(vec![("type", Json::Str("relay_config_response".into())), ("success", Json::Bool(true))]))
        }
        "set_volume" | "volume" => {
            if let Some(v) = map.get("value").or_else(|| map.get("volume")).and_then(|x| x.as_i64()) {
                set_system_volume(v as i32);
                Ok(obj(vec![
                    ("type", Json::Str("volume_response".into())),
                    ("success", Json::Bool(true)),
                    ("volume", Json::Num(get_current_volume() as f64)),
                ]))
            } else {
                Err("Missing volume".into())
            }
        }
        "set_mute" | "mute" => {
            let is_mute = map
                .get("value")
                .or_else(|| map.get("mute"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            static MUTE_LOCK: Mutex<()> = Mutex::new(());
            let _lock = MUTE_LOCK.lock().map_err(|_| "Volume is busy")?;
            let current = get_current_volume();
            if is_mute && current > 0 {
                atomic_write_bytes(Path::new(PRE_MUTE_VOLUME_FILE), current.to_string().as_bytes(), 0o600, false)
                    .map_err(|err| format!("Could not save previous volume: {err}"))?;
                set_system_volume(0);
            } else if !is_mute && current == 0 {
                let previous = fs::read_to_string(PRE_MUTE_VOLUME_FILE).ok()
                    .and_then(|value| value.trim().parse::<i32>().ok())
                    .filter(|value| (1..=100).contains(value))
                    .unwrap_or(10);
                set_system_volume(previous);
            }
            let current = get_current_volume();
            Ok(obj(vec![
                ("type", Json::Str("mute_response".into())),
                ("success", Json::Bool(true)),
                ("volume", Json::Num(current as f64)),
                ("mute", Json::Bool(current == 0)),
            ]))
        }
        "set_eq" => {
            let enabled = map.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            let preset = map.get("preset").and_then(|v| v.as_str()).unwrap_or("custom").to_string();
            let mut bands = [0.0f64; 5];
            if let Some(arr) = map.get("bands").and_then(|v| v.as_arr()) {
                for (i, v) in arr.iter().take(5).enumerate() {
                    bands[i] = v.as_f64().unwrap_or(0.0).clamp(-12.0, 12.0);
                }
            }
            let eq_j = obj(vec![
                ("enabled", Json::Bool(enabled)),
                ("preset", Json::Str(preset)),
                ("bands", Json::Arr(bands.iter().map(|&b| Json::Num(b)).collect())),
            ]);
            let _ = fs::create_dir_all("/var/lib/atrios");
            let _ = atomic_write_bytes(
                Path::new("/var/lib/atrios/eq.json"),
                format!("{}\n", eq_j.to_string_compact()).as_bytes(),
                0o644,
                false,
            );
            Ok(obj(vec![
                ("type", Json::Str("eq_response".into())),
                ("success", Json::Bool(true)),
                ("eq", eq_j),
            ]))
        }
        "get_audio_trims" => {
            let out = Command::new("/usr/lib/atrios/rotaryd")
                .args(["trims", "get"])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .map_err(|e| format!("Failed to read audio trims: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if err.is_empty() { "rotaryd trims get failed".into() } else { err });
            }
            let stdout = String::from_utf8_lossy(&out.stdout);
            let trims = Json::parse(stdout.trim())
                .map_err(|e| format!("Invalid audio trims JSON: {e}"))?;
            Ok(obj(vec![
                ("type", Json::Str("audio_trims_response".into())),
                ("success", Json::Bool(true)),
                ("trims", trims),
            ]))
        }
        "set_audio_trims" => {
            let parse_i32_bound = |key: &str, default: i32, lo: i32, hi: i32| -> Result<i32, String> {
                match map.get(key) {
                    None => Ok(default),
                    Some(v) => {
                        let raw = v.as_f64().ok_or_else(|| format!("Invalid numeric value for {key}"))?;
                        if !raw.is_finite() {
                            return Err(format!("Non-finite value for {key}"));
                        }
                        Ok((raw.round() as i32).clamp(lo, hi))
                    }
                }
            };
            let cur = crate::rotaryd::load_audio_trims();
            let woofer = parse_i32_bound("woofer_trim", cur.woofer_trim, -40, 40)?;
            let tweeters = parse_i32_bound("tweeters_trim", cur.tweeters_trim, -40, 40)?;
            let headphone = parse_i32_bound("headphone_trim", cur.headphone_trim, -40, 40)?;
            let quiet_enabled = match map.get("quiet_enabled") {
                None => cur.quiet_enabled,
                Some(Json::Bool(b)) => *b,
                Some(Json::Str(s)) => matches!(s.as_str(), "1" | "true" | "on"),
                Some(Json::Num(n)) => *n != 0.0,
                _ => return Err("Invalid value for quiet_enabled".into()),
            };
            let quiet_floor_db = parse_i32_bound("quiet_floor_db", cur.quiet_floor_db, -48, -6)?;
            let quiet_blend_pct = parse_i32_bound("quiet_blend_pct", cur.quiet_blend_pct, 15, 100)?;
            let out = Command::new("/usr/lib/atrios/rotaryd")
                .args([
                    "trims".to_string(),
                    "set".to_string(),
                    woofer.to_string(),
                    tweeters.to_string(),
                    headphone.to_string(),
                    if quiet_enabled { "1" } else { "0" }.to_string(),
                    quiet_floor_db.to_string(),
                    quiet_blend_pct.to_string(),
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .map_err(|e| format!("Failed to set audio trims: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if err.is_empty() { "rotaryd trims set failed".into() } else { err });
            }
            let stdout = String::from_utf8_lossy(&out.stdout);
            let trims = Json::parse(stdout.trim()).unwrap_or_else(|_| {
                obj(vec![
                    ("woofer_trim", Json::Num(woofer as f64)),
                    ("tweeters_trim", Json::Num(tweeters as f64)),
                    ("headphone_trim", Json::Num(headphone as f64)),
                    ("quiet_enabled", Json::Bool(quiet_enabled)),
                    ("quiet_floor_db", Json::Num(quiet_floor_db as f64)),
                    ("quiet_blend_pct", Json::Num(quiet_blend_pct as f64)),
                ])
            });
            Ok(obj(vec![
                ("type", Json::Str("audio_trims_response".into())),
                ("success", Json::Bool(true)),
                ("trims", trims),
            ]))
        }
        "audio_test" => {
            let _ = Command::new("/usr/lib/atrios/audio")
                .arg("test")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            Ok(obj(vec![
                ("type", Json::Str("action_response".into())),
                ("success", Json::Bool(true)),
                ("message", Json::Str("Audio chime triggered".into())),
            ]))
        }
        "sync_time" | "ntp_sync" => {
            let _ = Command::new("/usr/bin/atrios")
                .args(["time", "sync"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            Ok(build_status_payload())
        }
        "set_timezone" => {
            let tz = map.get("tz").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
            if !valid_timezone_name(tz) {
                return Err("Invalid timezone".into());
            }
            let _ = Command::new("/usr/bin/atrios")
                .args(["time", "tz", tz])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            unsafe { tzset() };
            Ok(build_status_payload())
        }
        "reboot" => {
            thread::spawn(|| {
                thread::sleep(Duration::from_secs(1));
                unsafe {
                    sync();
                    reboot(RB_AUTOBOOT);
                }
            });
            Ok(obj(vec![
                ("type", Json::Str("action_response".into())),
                ("success", Json::Bool(true)),
                ("message", Json::Str("Rebooting in 1s".into())),
            ]))
        }
        "set_screen" => {
            let mode = map.get("mode").and_then(|v| v.as_str()).unwrap_or("clock");
            if !matches!(mode, "clock" | "ticker" | "eyes" | "kisser" | "off") {
                return Err("Unsupported screen mode".into());
            }
            let generation = {
                let _g = SCREEN_LOCK.lock().unwrap();
                let gen = SCREEN_GEN.fetch_add(1, Ordering::SeqCst) + 1;
                for pat in [
                    "/usr/lib/atrios/light screen",
                    "/usr/bin/atrios screen",
                    "/usr/lib/atrios/atrios-runtime screen",
                ] {
                    let _ = Command::new("pkill")
                        .args(["-9", "-f", pat])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                if mode == "clock" {
                    let _ = fs::remove_file("/var/run/atrios/timer_display.json");
                }
                set_screen_mode(mode);
                if mode == "clock" {
                    // Immediately push a live clock frame so animation never stays frozen on /dev/fb0
                    let now_hm = crate::sys::format_local("%H:%M", None);
                    let buf = crate::light::render_clock_frame(&now_hm, crate::light::is_bt_active(), 200);
                    crate::light::screen_send_frame_raw(&buf);
                    // Ensure screend daemon is running to keep updating the clock every minute
                    let screend_alive = Command::new("pgrep")
                        .args(["-f", "/usr/lib/atrios/screend"])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    if !screend_alive {
                        let _ = Command::new("/usr/lib/atrios/screend")
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn();
                    }
                }
                if mode == "ticker" {
                    let text: String = map
                        .get("text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("AtriOS")
                        .chars()
                        .take(512)
                        .collect();
                    if let Ok(mut child) = Command::new("/usr/bin/atrios")
                        .args(["screen", "ticker", &text])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        thread::spawn(move || {
                            let _ = child.wait();
                            let _g = SCREEN_LOCK.lock().unwrap();
                            if SCREEN_GEN.load(Ordering::SeqCst) == gen && get_screen_mode() == "ticker" {
                                set_screen_mode("clock");
                            }
                        });
                    }
                } else if mode == "eyes" {
                    let st = map.get("state").and_then(|v| v.as_str()).unwrap_or("happy");
                    let _ = Command::new("/usr/bin/atrios")
                        .args(["screen", "eyes", st])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                } else if mode == "kisser" || mode == "off" {
                    let _ = Command::new("/usr/bin/atrios")
                        .args(["screen", mode])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                }
                gen
            };
            let _ = generation;
            Ok(build_status_payload())
        }
        "set_ring" => {
            if active_error().is_some()
                || get_buttons_state().1
                || Path::new("/var/run/atrios/ring_override").exists()
            {
                return Ok(obj(vec![
                    ("type", Json::Str("action_response".into())),
                    ("success", Json::Bool(false)),
                    ("message", Json::Str("Ring is displaying an error, microphone mute or volume".into())),
                ]));
            }
            let mode = map.get("mode").and_then(|v| v.as_str()).unwrap_or("off");
            let _ = Command::new("pkill")
                .args(["-f", "/usr/lib/atrios/light ring"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if mode == "volume" {
                let _ = Command::new("/usr/bin/atrios")
                    .args(["ring", "volume", &get_current_volume().to_string()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            } else if matches!(mode, "rainbow" | "amber" | "amber_green" | "red" | "blue" | "green" | "off") {
                let _ = fs::create_dir_all("/var/run/atrios");
                let _ = fs::write("/var/run/atrios/ring_mode", mode);
                let mut cmd = Command::new("/usr/bin/atrios");
                cmd.args(["ring", mode]);
                if mode == "amber" || mode == "amber_green" {
                    cmd.arg("0");
                }
                let _ = cmd.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
            }
            Ok(obj(vec![
                ("type", Json::Str("action_response".into())),
                ("success", Json::Bool(true)),
                ("message", Json::Str(format!("Ring: {mode}"))),
            ]))
        }
        "set_room" => {
            let room = map.get("room").and_then(Json::as_str).ok_or("Missing room")?.trim();
            if room.chars().count() > 50 || room.chars().any(char::is_control) {
                return Err("Название комнаты должно содержать до 50 символов".into());
            }
            atomic_write_bytes(Path::new(ROOM_FILE), room.as_bytes(), 0o600, true)
                .map_err(|error| format!("Could not save room: {error}"))?;
            Ok(build_status_payload())
        }
        "set_weather" => {
            let city = map.get("city").and_then(Json::as_str).ok_or("Missing city")?;
            let options = map.get("options").ok_or("Missing weather options")?;
            crate::weather::save(city, options)?;
            Ok(build_status_payload())
        }
        "get_weather" => {
            let forecast = crate::weather::forecast(None)
                .map_err(|error| {
                    eprintln!("[weather] {error}");
                    if error.starts_with("Выберите город") { error } else { "Не удалось получить данные о погоде.".to_string() }
                })?;
            Ok(obj(vec![("type", Json::Str("weather_forecast".into())), ("forecast", Json::Str(forecast))]))
        }
        "set_music_quality" => {
            crate::ymusic::set_music_quality(map.get("quality").and_then(Json::as_str).ok_or("Missing music quality")?)?;
            Ok(build_status_payload())
        }
        "bt_pair" => {
            let secs = map.get("seconds").and_then(|v| v.as_i64()).unwrap_or(120).clamp(10, 300);
            set_bt_visibility("pair", Some(secs))
        }
        "bt_speaker" => {
            let enabled = map.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            if enabled {
                let running = Command::new("pgrep")
                    .args(["-f", "/usr/sbin/bt-speaker-daemon"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if !running && Path::new("/usr/sbin/bt-speaker-daemon").exists() {
                    let _ = Command::new("/usr/sbin/bt-speaker-daemon")
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn();
                }
            } else {
                let _ = Command::new("pkill")
                    .args(["-f", "/usr/sbin/bt-speaker-daemon"])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = fs::create_dir_all("/var/run/atrios");
                let _ = fs::write(BT_ACTIVE_FILE, "0");
            }
            Ok(obj(vec![
                ("type", Json::Str("action_response".into())),
                ("success", Json::Bool(true)),
                ("is_speaker_mode", Json::Bool(enabled)),
                (
                    "message",
                    Json::Str(if enabled { "Bluetooth speaker enabled" } else { "Bluetooth speaker disabled" }.into()),
                ),
            ]))
        }
        "ymusic_status" => Ok(obj(vec![
            ("type", Json::Str("ymusic_status".into())),
            ("success", Json::Bool(true)),
            ("ymusic", crate::ymusic::read_status_json()),
        ])),
        "ymusic_login" => {
            let token = map.get("token").and_then(|v| v.as_str()).unwrap_or("");
            match crate::ymusic::login_with_token(token) {
                Ok(st) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_login_response".into())),
                    ("success", Json::Bool(true)),
                    ("message", Json::Str(format!("Signed in as {}", st.display_name))),
                    ("ymusic", st.to_json()),
                ])),
                Err(e) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_login_response".into())),
                    ("success", Json::Bool(false)),
                    ("message", Json::Str(e)),
                    ("ymusic", crate::ymusic::read_status_json()),
                ])),
            }
        }
        "ymusic_logout" => {
            let st = crate::ymusic::logout();
            Ok(obj(vec![
                ("type", Json::Str("ymusic_logout_response".into())),
                ("success", Json::Bool(true)),
                ("message", Json::Str("Logged out".into())),
                ("ymusic", st.to_json()),
            ]))
        }
        "set_ynison_enabled" => {
            let en = map.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            crate::ynison::set_ynison_enabled(en);
            let st = crate::ymusic::read_status();
            Ok(obj(vec![
                ("type", Json::Str("ymusic_status".into())),
                ("success", Json::Bool(true)),
                ("ynison_enabled", Json::Bool(en)),
                ("ymusic", st.to_json()),
            ]))
        }
        "ymusic_orbs" => {
            match crate::ymusic::fetch_orbs_json() {
                Ok(orbs) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_orbs_response".into())),
                    ("success", Json::Bool(true)),
                    ("orbs", Json::Arr(orbs)),
                ])),
                Err(e) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_orbs_response".into())),
                    ("success", Json::Bool(false)),
                    ("message", Json::Str(e)),
                    ("orbs", Json::Arr(Vec::new())),
                ])),
            }
        }
        "ymusic_collection" => {
            match crate::ymusic::fetch_collection_json() {
                Ok(col) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_collection_response".into())),
                    ("success", Json::Bool(true)),
                    ("collection", col),
                ])),
                Err(e) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_collection_response".into())),
                    ("success", Json::Bool(false)),
                    ("message", Json::Str(e)),
                ])),
            }
        }
        "ymusic_search" => {
            let q = map.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
            if q.is_empty() {
                Ok(obj(vec![
                    ("type", Json::Str("ymusic_search_response".into())),
                    ("success", Json::Bool(true)),
                    ("tracks", Json::Arr(Vec::new())),
                    ("albums", Json::Arr(Vec::new())),
                ]))
            } else {
                match crate::ymusic::search_catalog_json(q) {
                    Ok((tracks, albums)) => Ok(obj(vec![
                        ("type", Json::Str("ymusic_search_response".into())),
                        ("success", Json::Bool(true)),
                        ("query", Json::Str(q.into())),
                        ("tracks", Json::Arr(tracks)),
                        ("albums", Json::Arr(albums)),
                    ])),
                    Err(e) => Ok(obj(vec![
                        ("type", Json::Str("ymusic_search_response".into())),
                        ("success", Json::Bool(false)),
                        ("message", Json::Str(e)),
                        ("tracks", Json::Arr(Vec::new())),
                        ("albums", Json::Arr(Vec::new())),
                    ])),
                }
            }
        }
        "ymusic_play" => {
            let mode = map.get("mode").and_then(|v| v.as_str()).unwrap_or("wave");
            let query = map.get("query").and_then(|v| v.as_str());
            match crate::ymusic::trigger_play(mode, query) {
                Ok(st) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_play_response".into())),
                    ("success", Json::Bool(true)),
                    ("message", Json::Str(format!("Starting Yandex Music ({mode})"))),
                    ("ymusic", st.to_json()),
                ])),
                Err(e) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_play_response".into())),
                    ("success", Json::Bool(false)),
                    ("message", Json::Str(e)),
                    ("ymusic", crate::ymusic::read_status_json()),
                ])),
            }
        }
        "ymusic_control" => {
            let action = map.get("action").and_then(|v| v.as_str()).unwrap_or("");
            match crate::ymusic::trigger_control(action) {
                Ok(st) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_control_response".into())),
                    ("success", Json::Bool(true)),
                    ("message", Json::Str(format!("Yandex Music: {action}"))),
                    ("ymusic", st.to_live_json()),
                ])),
                Err(e) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_control_response".into())),
                    ("success", Json::Bool(false)),
                    ("message", Json::Str(e)),
                    ("ymusic", crate::ymusic::read_status_json()),
                ])),
            }
        }
        "ymusic_seek" => {
            let pos_ms = map
                .get("position_ms")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                .max(0);
            let id = map.get("seek_id").and_then(Json::as_str).unwrap_or("");
            let track = map.get("track_id").and_then(Json::as_str).unwrap_or("");
            match crate::ymusic::trigger_seek(pos_ms, id, track) {
                Ok(st) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_seek_response".into())),
                    ("success", Json::Bool(true)),
                    ("seek_id", Json::Str(id.into())),
                    ("ymusic", st.to_live_json()),
                ])),
                Err(e) => Ok(obj(vec![
                    ("type", Json::Str("ymusic_seek_response".into())),
                    ("success", Json::Bool(false)),
                    ("seek_id", Json::Str(id.into())),
                    ("message", Json::Str(e)),
                    ("ymusic", crate::ymusic::read_status_json()),
                ])),
            }
        }
        "ota_status" => Ok(obj(vec![
            ("type", Json::Str("ota_status".into())),
            ("success", Json::Bool(true)),
            ("ota", crate::ota::read_ota_status_json()),
        ])),
        "ota_check" => {
            if crate::ota::is_ota_busy() {
                return Ok(obj(vec![
                    ("type", Json::Str("ota_check_response".into())),
                    ("success", Json::Bool(true)),
                    ("message", Json::Str("OTA operation already in progress".into())),
                    ("ota", crate::ota::read_ota_status_json()),
                ]));
            }
            let ota = crate::ota::mark_ota_starting("checking", "checking", "Checking for firmware updates...");
            match spawn_ota_bg("check", &[]) {
                Ok(()) => Ok(obj(vec![
                    ("type", Json::Str("ota_check_response".into())),
                    ("success", Json::Bool(true)),
                    ("message", Json::Str("Update check started".into())),
                    ("ota", ota),
                ])),
                Err(e) => Ok(obj(vec![
                    ("type", Json::Str("ota_check_response".into())),
                    ("success", Json::Bool(false)),
                    ("message", Json::Str(e)),
                    ("ota", crate::ota::read_ota_status_json()),
                ])),
            }
        }
        "ota_apply" => {
            if crate::ota::is_ota_busy() {
                return Ok(obj(vec![
                    ("type", Json::Str("ota_apply_response".into())),
                    ("success", Json::Bool(true)),
                    ("message", Json::Str("OTA operation already in progress".into())),
                    ("ota", crate::ota::read_ota_status_json()),
                ]));
            }
            let do_reboot = map.get("reboot").and_then(|v| v.as_bool()).unwrap_or(true);
            let ota = crate::ota::mark_ota_starting("downloading", "downloading", "Starting firmware update...");
            let args: &[&str] = if do_reboot { &["--reboot"] } else { &[] };
            match spawn_ota_bg("update", args) {
                Ok(()) => Ok(obj(vec![
                    ("type", Json::Str("ota_apply_response".into())),
                    ("success", Json::Bool(true)),
                    ("message", Json::Str("OTA update started".into())),
                    ("ota", ota),
                ])),
                Err(e) => Ok(obj(vec![
                    ("type", Json::Str("ota_apply_response".into())),
                    ("success", Json::Bool(false)),
                    ("message", Json::Str(e)),
                    ("ota", crate::ota::read_ota_status_json()),
                ])),
            }
        }
        "ota_rollback" => {
            if !crate::ota::rollback_available() {
                return Ok(obj(vec![
                    ("type", Json::Str("ota_rollback_response".into())),
                    ("success", Json::Bool(false)),
                    ("message", Json::Str("No rollback snapshot available".into())),
                    ("ota", crate::ota::read_ota_status_json()),
                ]));
            }
            if crate::ota::is_ota_busy() {
                return Ok(obj(vec![
                    ("type", Json::Str("ota_rollback_response".into())),
                    ("success", Json::Bool(true)),
                    ("message", Json::Str("OTA operation already in progress".into())),
                    ("ota", crate::ota::read_ota_status_json()),
                ]));
            }
            let do_reboot = map.get("reboot").and_then(|v| v.as_bool()).unwrap_or(false);
            let ota = crate::ota::mark_ota_starting("rolling_back", "rolling_back", "Rolling back firmware...");
            let args: &[&str] = if do_reboot { &["--reboot"] } else { &[] };
            match spawn_ota_bg("rollback", args) {
                Ok(()) => Ok(obj(vec![
                    ("type", Json::Str("ota_rollback_response".into())),
                    ("success", Json::Bool(true)),
                    ("message", Json::Str("OTA rollback started".into())),
                    ("ota", ota),
                ])),
                Err(e) => Ok(obj(vec![
                    ("type", Json::Str("ota_rollback_response".into())),
                    ("success", Json::Bool(false)),
                    ("message", Json::Str(e)),
                    ("ota", crate::ota::read_ota_status_json()),
                ])),
            }
        }
        "get_timers" => {
            let timers = timers_json_at(Path::new(TIMERS_FILE), now_unix_i64());
            Ok(obj(vec![
                ("type", Json::Str("timers_response".into())),
                ("success", Json::Bool(true)),
                ("timers", Json::Arr(timers)),
            ]))
        }
        "set_timer" => {
            let Some(raw_secs) = map.get("secs").or_else(|| map.get("seconds")).and_then(|v| v.as_i64()) else {
                return Err("Missing timer secs".into());
            };
            if !(1..=86400).contains(&raw_secs) {
                return Err("Timer secs must be between 1 and 86400".into());
            }
            let now = now_unix_i64();
            let mut timers = timers_json_at(Path::new(TIMERS_FILE), now);
            let next_id = timers
                .iter()
                .filter_map(|t| t.get("id").and_then(|v| v.as_i64()))
                .max()
                .unwrap_or(0)
                + 1;
            timers.push(obj(vec![
                ("id", Json::Num(next_id as f64)),
                ("fire_at", Json::Num((now + raw_secs) as f64)),
                ("total_secs", Json::Num(raw_secs as f64)),
                ("remaining_secs", Json::Num(raw_secs as f64)),
            ]));
            save_timers_at(Path::new(TIMERS_FILE), &timers);
            let disp = obj(vec![
                ("timer_id", Json::Num(next_id as f64)),
                ("until", Json::Num((now + 5) as f64)),
                ("pinned", Json::Bool(false)),
            ]);
            let _ = fs::write("/var/run/atrios/timer_display.json", disp.to_string_compact());
            Ok(obj(vec![
                ("type", Json::Str("timers_response".into())),
                ("success", Json::Bool(true)),
                ("message", Json::Str("Timer set".into())),
                ("timers", Json::Arr(timers)),
            ]))
        }
        "cancel_timers" => {
            let now = now_unix_i64();
            let mut timers = timers_json_at(Path::new(TIMERS_FILE), now);
            if let Some(id) = map.get("id").and_then(|v| v.as_i64()) {
                timers.retain(|t| t.get("id").and_then(|v| v.as_i64()) != Some(id));
            } else {
                timers.clear();
            }
            save_timers_at(Path::new(TIMERS_FILE), &timers);
            if timers.is_empty() {
                let _ = fs::remove_file("/var/run/atrios/timer_display.json");
            }
            Ok(obj(vec![
                ("type", Json::Str("timers_response".into())),
                ("success", Json::Bool(true)),
                ("message", Json::Str("Timers cancelled".into())),
                ("timers", Json::Arr(timers)),
            ]))
        }
        "get_alarms" => {
            let alarms = alarms_json_at(Path::new(ALARMS_FILE));
            Ok(obj(vec![
                ("type", Json::Str("alarms_response".into())),
                ("success", Json::Bool(true)),
                ("alarms", Json::Arr(alarms)),
            ]))
        }
        "set_alarm" => {
            let Some(hour) = map.get("hour").and_then(|v| v.as_i64()) else {
                return Err("Missing alarm hour".into());
            };
            let Some(minute) = map.get("minute").and_then(|v| v.as_i64()) else {
                return Err("Missing alarm minute".into());
            };
            if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
                return Err("Invalid alarm hour/minute".into());
            }
            let enabled = map.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            let mut alarms = alarms_json_at(Path::new(ALARMS_FILE));
            alarms.retain(|a| {
                !(a.get("hour").and_then(|v| v.as_i64()) == Some(hour)
                    && a.get("minute").and_then(|v| v.as_i64()) == Some(minute))
            });
            let next_id = alarms
                .iter()
                .filter_map(|a| a.get("id").and_then(|v| v.as_i64()))
                .max()
                .unwrap_or(0)
                + 1;
            alarms.push(obj(vec![
                ("id", Json::Num(next_id as f64)),
                ("hour", Json::Num(hour as f64)),
                ("minute", Json::Num(minute as f64)),
                ("enabled", Json::Bool(enabled)),
            ]));
            save_alarms_at(Path::new(ALARMS_FILE), &alarms);
            Ok(obj(vec![
                ("type", Json::Str("alarms_response".into())),
                ("success", Json::Bool(true)),
                ("message", Json::Str("Alarm set".into())),
                ("alarms", Json::Arr(alarms)),
            ]))
        }
        "cancel_alarms" => {
            let mut alarms = alarms_json_at(Path::new(ALARMS_FILE));
            if let Some(id) = map.get("id").and_then(|v| v.as_i64()) {
                alarms.retain(|a| a.get("id").and_then(|v| v.as_i64()) != Some(id));
            } else {
                alarms.clear();
            }
            save_alarms_at(Path::new(ALARMS_FILE), &alarms);
            Ok(obj(vec![
                ("type", Json::Str("alarms_response".into())),
                ("success", Json::Bool(true)),
                ("message", Json::Str("Alarms cancelled".into())),
                ("alarms", Json::Arr(alarms)),
            ]))
        }
        "bt_hide" => set_bt_visibility("hide", None),
        "bt_unpair" => {
            let mac = map.get("mac").and_then(|v| v.as_str()).unwrap_or("all");
            let _ = Command::new("/usr/bin/atrios").args(["bt", "unpair", mac]).status();
            Ok(build_status_payload())
        }
        "term_e2ee_init" => {
            let connection_id = connection_id.ok_or("E2EE terminal requires a local Bluetooth client")?;
            let client_pub = map.get("client_pub").and_then(|v| v.as_str()).unwrap_or("").trim().to_ascii_lowercase();
            let client_nonce = map.get("client_nonce").and_then(|v| v.as_str()).unwrap_or("").trim().to_ascii_lowercase();
            let client_pub_bytes = crate::e2ee::hex_decode(&client_pub)?;
            let nonce_bytes = crate::e2ee::hex_decode(&client_nonce)?;
            if client_pub_bytes.len() != 32 || !(8..=32).contains(&nonce_bytes.len()) {
                return Err("Invalid client_pub or client_nonce in term_e2ee_init".into());
            }
            let mut priv_k = [0u8; 32];
            let mut sid_raw = [0u8; 8];
            crate::e2ee::random_bytes(&mut priv_k)?;
            crate::e2ee::random_bytes(&mut sid_raw)?;
            let pub_k = crate::e2ee::x25519_public_key(&priv_k);
            let pub_hex = crate::sys::hex_lower(&pub_k);
            let sid = crate::sys::hex_lower(&sid_raw);
            let device_id = crate::hardware::device_identity().device_id;
            let transcript = format!(
                "atrios-term-e2ee-v2|{device_id}|{sid}|{client_pub}|{client_nonce}|{pub_hex}"
            );
            let (identity_pub, sig_b64) = crate::e2ee::sign_handshake_transcript(transcript.as_bytes())?;
            let key_path = format!("/var/run/atrios/term_e2ee-{}.key", connection_id);
            fs::create_dir_all("/var/run/atrios").map_err(|e| e.to_string())?;
            let key_line = format!("{}:{}:{}\n", sid, crate::sys::hex_lower(&priv_k), client_pub);
            atomic_write_bytes(Path::new(&key_path), key_line.as_bytes(), 0o600, false)
                .map_err(|e| format!("Failed storing temporary E2EE session: {e}"))?;
            if let Ok(mut used) = e2ee_used_ivs().lock() {
                used.insert(connection_id.to_string(), Vec::new());
            } else {
                let _ = fs::remove_file(&key_path);
                return Err("E2EE replay state unavailable".into());
            }
            Ok(obj(vec![
                ("type", Json::Str("term_e2ee_init_response".into())),
                ("success", Json::Bool(true)),
                ("sid", Json::Str(sid)),
                ("pub", Json::Str(pub_hex)),
                ("device_id", Json::Str(device_id)),
                ("identity_pub", Json::Str(identity_pub)),
                ("sig", Json::Str(sig_b64)),
            ]))
        }
        "term_e2ee_exec" => {
            let connection_id = connection_id.ok_or("E2EE terminal requires a local Bluetooth client")?;
            let sid = map.get("sid").and_then(|v| v.as_str()).unwrap_or("").trim();
            let peer_pub_hex = map.get("pub").and_then(|v| v.as_str()).unwrap_or("").trim().to_ascii_lowercase();
            let iv_hex = map.get("iv").and_then(|v| v.as_str()).unwrap_or("");
            let ct_hex = map.get("ct").and_then(|v| v.as_str()).unwrap_or("");
            let mac_hex = map.get("mac").and_then(|v| v.as_str()).unwrap_or("");
            let key_path = format!("/var/run/atrios/term_e2ee-{}.key", connection_id);
            let key_txt = fs::read_to_string(&key_path).map_err(|_| "E2EE session not initialized")?;
            let mut parts = key_txt.trim().splitn(3, ':');
            let stored_sid = parts.next().ok_or("Invalid E2EE session state")?;
            let priv_hex = parts.next().ok_or("Invalid E2EE session state")?;
            let bound_client_pub = parts.next().ok_or("E2EE session missing bound client_pub")?;
            if stored_sid != sid {
                return Err("E2EE session expired — reconnect terminal".into());
            }
            if peer_pub_hex != bound_client_pub {
                return Err("E2EE client_pub mismatch with signed handshake".into());
            }
            let priv_vec = crate::e2ee::hex_decode(priv_hex)?;
            let peer_vec = crate::e2ee::hex_decode(&peer_pub_hex)?;
            let iv_vec = crate::e2ee::hex_decode(iv_hex)?;
            let ct_vec = crate::e2ee::hex_decode(ct_hex)?;
            let mac_vec = crate::e2ee::hex_decode(mac_hex)?;
            if priv_vec.len() != 32 || peer_vec.len() != 32 || iv_vec.len() != 12 || mac_vec.len() != 32 {
                return Err("Invalid E2EE field lengths".into());
            }
            let priv_k: [u8; 32] = priv_vec.try_into().unwrap();
            let peer_pub: [u8; 32] = peer_vec.try_into().unwrap();
            let iv: [u8; 12] = iv_vec.try_into().unwrap();
            let mac: [u8; 32] = mac_vec.try_into().unwrap();
            let shared = crate::e2ee::x25519(&priv_k, &peer_pub);
            if shared.iter().all(|b| *b == 0) {
                return Err("Invalid low-order E2EE public key".into());
            }
            let pt = crate::e2ee::decrypt_e2ee(&shared, &iv, &ct_vec, &mac)?;
            let shell_cmd = String::from_utf8_lossy(&pt).trim().to_string();
            if shell_cmd.is_empty() || shell_cmd.len() > 2048 {
                return Err("Empty or oversized command".into());
            }
            {
                let mut sessions = e2ee_used_ivs().lock().map_err(|_| "E2EE replay state unavailable")?;
                let used = sessions.get_mut(connection_id).ok_or("E2EE session expired")?;
                if used.contains(&iv) { return Err("Replayed E2EE command rejected".into()); }
                if used.len() >= 1024 { return Err("E2EE session command limit reached".into()); }
                used.push(iv);
            }
            let child = Command::new("/usr/bin/timeout")
                .args(["--signal=TERM", "--kill-after=1s", "8s", "/usr/bin/setpriv", "--no-new-privs", "--reuid=65534", "--regid=65534", "--clear-groups", "/bin/sh", "-c", &shell_cmd])
                .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
                .map_err(|e| format!("Restricted terminal command launch failed: {e}"))?;
            let (status, stdout, stderr) = collect_limited_output(child, 7168)?;
            let mut combined = String::from_utf8_lossy(&stdout).to_string();
            if !stderr.is_empty() {
                if !combined.is_empty() && !combined.ends_with('\n') { combined.push('\n'); }
                combined.push_str(&String::from_utf8_lossy(&stderr));
            }
            if status.code() == Some(124) || status.code() == Some(137) {
                combined.push_str("\n[command timed out after 8 seconds]");
            }
            if combined.len() > 14000 {
                truncate_utf8(&mut combined, 14000);
                combined.push_str("\n... [truncated]");
            }
            let mut resp_iv = [0u8; 12];
            crate::e2ee::random_bytes(&mut resp_iv)?;
            let (resp_ct, resp_mac) = crate::e2ee::encrypt_e2ee(&shared, &resp_iv, combined.as_bytes());
            Ok(obj(vec![
                ("type", Json::Str("term_e2ee_response".into())),
                ("success", Json::Bool(true)),
                ("sid", Json::Str(sid.into())),
                ("iv", Json::Str(crate::sys::hex_lower(&resp_iv))),
                ("ct", Json::Str(crate::sys::hex_lower(&resp_ct))),
                ("mac", Json::Str(crate::sys::hex_lower(&resp_mac))),
            ]))
        }
        "wifi_connect" => {
            mark_initial_setup_done();
            let ssid = map.get("ssid").and_then(|v| v.as_str()).unwrap_or("");
            let psk = map.get("psk").and_then(|v| v.as_str()).unwrap_or("");
            if !ssid.is_empty() {
                let _ = Command::new("/usr/lib/atrios/wireless")
                    .args(["wifi", "connect", ssid, psk])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
                return Ok(obj(vec![
                    ("type", Json::Str("action_response".into())),
                    ("success", Json::Bool(true)),
                    ("message", Json::Str(format!("Connecting to {ssid}..."))),
                ]));
            }
            Err("Missing SSID".into())
        }
        _ => Err(format!("Unknown command: {cmd}")),
    }
}

fn handle_client(fd: c_int, mac: String) {
    let connection_id = match new_e2ee_connection_id() {
        Ok(id) => id,
        Err(e) => {
            eprintln!("[bt-control] Failed to allocate terminal session ID: {e}");
            unsafe { close(fd) };
            return;
        }
    };
    let _session_cleanup = E2eeSessionCleanup(connection_id.clone());
    println!("[bt-control] Client connected via Bluetooth RFCOMM: {mac}");
    if !send_json_line(fd, &build_status_payload()) {
        unsafe { close(fd) };
        return;
    }
    let tv = Timeval { tv_sec: 0, tv_usec: 150_000 };
    unsafe {
        setsockopt(
            fd,
            SOL_SOCKET,
            SO_RCVTIMEO,
            &tv as *const Timeval as *const c_void,
            std::mem::size_of::<Timeval>() as u32,
        );
    }

    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 1024];
    let mut last_input = Instant::now();
    let mut last_hb = Instant::now();
    let mut last_vol = get_current_volume();
    let mut last_btns = get_buttons_state();
    let mut last_ota_sig = {
        let o = crate::ota::read_ota_status();
        format!("{}:{}:{}", o.state, o.progress, o.updated_ts)
    };
    let mut last_ym_sig = {
        let y = crate::ymusic::read_status();
        format!("{}:{}:{}:{}:{}", y.state, y.track_id, y.liked, y.seq, y.updated_ms)
    };

    loop {
        if last_input.elapsed().as_secs() > IDLE_TIMEOUT_SECS {
            break;
        }
        let n = unsafe { recv(fd, tmp.as_mut_ptr() as *mut c_void, tmp.len(), 0) };
        if n == 0 {
            break;
        }
        if n > 0 {
            last_input = Instant::now();
            buf.extend_from_slice(&tmp[..n as usize]);
            if buf.len() > MAX_LINE_BYTES {
                break;
            }
            while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                let raw: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&raw[..raw.len() - 1]).trim().to_string();
                if line.is_empty() {
                    continue;
                }
                match Json::parse(&line).and_then(|c| process_command_for_connection(&c, Some(&connection_id))) {
                    Ok(resp) => {
                        if !send_json_line(fd, &resp) {
                            unsafe { close(fd) };
                            return;
                        }
                    }
                    Err(e) => {
                        let _ = send_json_line(fd, &obj(vec![("type", Json::Str("error".into())), ("message", Json::Str(e))]));
                    }
                }
            }
        } else {
            let err = std::io::Error::last_os_error();
            if err.kind() != std::io::ErrorKind::WouldBlock && err.kind() != std::io::ErrorKind::TimedOut {
                break;
            }
        }

        let cur_vol = get_current_volume();
        if cur_vol != last_vol {
            last_vol = cur_vol;
            if !send_json_line(
                fd,
                &obj(vec![
                    ("type", Json::Str("volume_change".into())),
                    ("volume", Json::Num(cur_vol as f64)),
                    ("mute", Json::Bool(cur_vol == 0)),
                ]),
            ) {
                break;
            }
        }
        let cur_btns = get_buttons_state();
        if cur_btns != last_btns {
            last_btns = cur_btns;
            if !send_json_line(
                fd,
                &obj(vec![
                    ("type", Json::Str("buttons_change".into())),
                    ("action_pressed", Json::Bool(cur_btns.0)),
                    ("mic_muted", Json::Bool(cur_btns.1)),
                ]),
            ) {
                break;
            }
        }
        let cur_ota = crate::ota::read_ota_status();
        let cur_ota_sig = format!("{}:{}:{}", cur_ota.state, cur_ota.progress, cur_ota.updated_ts);
        if cur_ota_sig != last_ota_sig {
            last_ota_sig = cur_ota_sig;
            if !send_json_line(
                fd,
                &obj(vec![
                    ("type", Json::Str("ota_status".into())),
                    ("ota", cur_ota.to_json()),
                ]),
            ) {
                break;
            }
        }
        let cur_ym = crate::ymusic::read_status();
        let cur_ym_sig = format!("{}:{}:{}:{}:{}", cur_ym.state, cur_ym.track_id, cur_ym.liked, cur_ym.seq, cur_ym.updated_ms);
        if cur_ym_sig != last_ym_sig {
            last_ym_sig = cur_ym_sig;
            if !send_json_line(
                fd,
                &obj(vec![
                    ("type", Json::Str("ymusic_status".into())),
                    ("ymusic", crate::ymusic::read_status_json()),
                ]),
            ) {
                break;
            }
        }
        if last_hb.elapsed() >= Duration::from_secs(4) {
            last_hb = Instant::now();
            if !send_json_line(fd, &build_status_payload()) {
                break;
            }
        }
    }
    unsafe { close(fd) };
    println!("[bt-control] Client disconnected: {mac}");
}


fn device_relay_id() -> String {
    crate::hardware::device_identity().device_id
}

fn spawn_wifi_relay_realtime_push() {
    thread::spawn(|| {
        let mut last_vol = get_current_volume();
        let mut last_btns = get_buttons_state();
        let mut last_push = std::time::Instant::now() - Duration::from_secs(10);
        loop {
            thread::sleep(Duration::from_millis(80));
            let cur_vol = get_current_volume();
            let cur_btns = get_buttons_state();
            if cur_vol == last_vol && cur_btns == last_btns {
                continue;
            }
            // Coalesce rapid rotary turns (wait 100ms, enforce >=150ms spacing)
            thread::sleep(Duration::from_millis(100));
            let final_vol = get_current_volume();
            let final_btns = get_buttons_state();
            let vol_changed = final_vol != last_vol;
            let btns_changed = final_btns != last_btns;
            last_vol = final_vol;
            last_btns = final_btns;
            if !vol_changed && !btns_changed {
                continue;
            }
            if last_push.elapsed() < Duration::from_millis(140) {
                thread::sleep(Duration::from_millis(140) - last_push.elapsed());
            }
            let cfg = crate::relay_config::load_config();
            let base = cfg.server.trim().trim_end_matches('/').to_string();
            let token = cfg.token.trim().to_string();
            let ca_owned = if cfg.ca_file.is_empty() { None } else { Some(cfg.ca_file.clone()) };
            if !base.starts_with("https://") || token.is_empty() {
                continue;
            }
            let ident = crate::hardware::device_identity();
            let auth = format!("Bearer {token}");
            let hdrs = [
                ("Authorization", auth.as_str()),
                ("X-Atri-Device-Id", ident.device_id.as_str()),
                ("X-Atri-Device-Key", ident.device_key.as_str()),
                ("X-Atri-Hw-Hash", ident.hw_hash.as_str()),
            ];
            if btns_changed {
                // Full status push via ?nowait=1 so mic_muted and buttons update immediately
                let poll_url = format!("{base}/relay/v1/device/{}/poll?nowait=1", ident.device_id);
                let payload = obj(vec![
                    ("device_id", Json::Str(ident.device_id.clone())),
                    ("device_key", Json::Str(ident.device_key.clone())),
                    ("hw_hash", Json::Str(ident.hw_hash.clone())),
                    ("status", build_status_payload()),
                ]);
                let _ = crate::https::request_json(&poll_url, Some(&payload), &hdrs, ca_owned.as_deref(), 5, 64 * 1024, None);
            } else if vol_changed {
                // Ultra-lightweight 60-byte volume_change push via /reply (updates relay status in ~15ms!)
                let reply_url = format!("{base}/relay/v1/device/{}/reply", ident.device_id);
                let payload = obj(vec![
                    ("device_id", Json::Str(ident.device_id.clone())),
                    ("device_key", Json::Str(ident.device_key.clone())),
                    ("hw_hash", Json::Str(ident.hw_hash.clone())),
                    ("cmd_id", Json::Str(String::new())),
                    ("reply", obj(vec![
                        ("type", Json::Str("volume_change".into())),
                        ("volume", Json::Num(final_vol as f64)),
                        ("mute", Json::Bool(final_vol == 0)),
                    ])),
                ]);
                let _ = crate::https::request_json(&reply_url, Some(&payload), &hdrs, ca_owned.as_deref(), 5, 64 * 1024, None);
            }
            last_push = std::time::Instant::now();
        }
    });
}

fn spawn_wifi_relay_worker() {
    spawn_wifi_relay_realtime_push();
    thread::spawn(|| {
        let did = device_relay_id();
        println!("[wifi-relay] fast worker started (device_id={did})");
        let mut last_full_status = std::time::Instant::now() - Duration::from_secs(60);
        let mut cached_status = build_status_payload();
        loop {
            let cfg = crate::relay_config::load_config();
            let base = cfg.server.trim().trim_end_matches('/').to_string();
            let token = cfg.token.trim().to_string();
            let ca_owned = if cfg.ca_file.is_empty() { None } else { Some(cfg.ca_file.clone()) };
            if !base.starts_with("https://") || token.is_empty() {
                thread::sleep(Duration::from_secs(5));
                continue;
            }
            if last_full_status.elapsed() >= Duration::from_secs(10) {
                cached_status = build_status_payload();
                last_full_status = std::time::Instant::now();
            } else if let Json::Obj(ref mut pairs) = cached_status {
                // Always inject live ymusic, volume/mute, and EQ (~0.1ms local reads) so relay NEVER serves stale track/vol/EQ!
                let live_ym = crate::ymusic::read_status_json();
                let live_eq = read_eq_info();
                let live_vol = get_current_volume();
                if let Some(entry) = pairs.iter_mut().find(|(k, _)| k.as_str() == "ymusic") {
                    *entry.1 = live_ym;
                }
                if let Some(entry) = pairs.iter_mut().find(|(k, _)| k.as_str() == "eq") {
                    *entry.1 = live_eq;
                }
                for (key, value) in [
                    ("music_quality", Json::Str(crate::ymusic::music_quality().into())),
                    ("room", Json::Str(fs::read_to_string(ROOM_FILE).unwrap_or_default().trim().to_string())),
                    ("weather", crate::weather::settings()),
                ] {
                    if let Some(cached) = pairs.get_mut(key) {
                        *cached = value;
                    }
                }
                if let Some(Json::Obj(bt)) = pairs.get_mut("bluetooth") {
                    write_bt_privacy(bt);
                }
                if let Some((_, Json::Obj(ref mut audio_pairs))) = pairs.iter_mut().find(|(k, _)| k.as_str() == "audio") {
                    if let Some(ve) = audio_pairs.iter_mut().find(|(k, _)| k.as_str() == "volume") {
                        *ve.1 = Json::Num(live_vol as f64);
                    }
                    if let Some(me) = audio_pairs.iter_mut().find(|(k, _)| k.as_str() == "mute") {
                        *me.1 = Json::Bool(live_vol == 0);
                    }
                }
            }
            let ident = crate::hardware::device_identity();
            let auth = format!("Bearer {token}");
            let hdrs = [
                ("Authorization", auth.as_str()),
                ("X-Atri-Device-Id", ident.device_id.as_str()),
                ("X-Atri-Device-Key", ident.device_key.as_str()),
                ("X-Atri-Hw-Hash", ident.hw_hash.as_str()),
            ];
            let poll_url = format!("{base}/relay/v1/device/{}/poll", ident.device_id);
            let payload = obj(vec![
                ("device_id", Json::Str(ident.device_id.clone())),
                ("device_key", Json::Str(ident.device_key.clone())),
                ("hw_hash", Json::Str(ident.hw_hash.clone())),
                ("status", cached_status.clone()),
            ]);
            match crate::https::request_json(&poll_url, Some(&payload), &hdrs, ca_owned.as_deref(), 25, 512 * 1024, None) {
                Ok(resp) => {
                    if let Some(cmd_id) = resp.get_str("cmd_id").filter(|s| !s.is_empty()).map(|s| s.to_string()) {
                        if let Some(cmd_payload) = resp.get("payload").cloned() {
                            let cmd_name = cmd_payload.get_str("cmd").unwrap_or("").to_string();
                            let is_fast_state_cmd = matches!(
                                cmd_name.as_str(),
                                "set_volume" | "volume" | "set_mute" | "mute" | "set_eq" | "set_audio_trims" | "ymusic_control" | "ymusic_play" | "ymusic_seek"
                            );
                            let base_c = base.clone();
                            let auth_c = auth.clone();
                            let ident_c = ident.clone();
                            let ca_c = ca_owned.clone();
                            if is_fast_state_cmd {
                                // Execute fast state mutation inline (~5-90ms) BEFORE re-entering /poll so the very next /poll pushes the NEW track/vol/EQ!
                                let reply = match process_command(&cmd_payload) {
                                    Ok(r) => r,
                                    Err(e) => obj(vec![
                                        ("type", Json::Str("error".into())),
                                        ("error", Json::Str(e)),
                                    ]),
                                };
                                thread::spawn(move || {
                                    let reply_url = format!("{base_c}/relay/v1/device/{}/reply", ident_c.device_id);
                                    let reply_body = obj(vec![
                                        ("cmd_id", Json::Str(cmd_id)),
                                        ("reply", reply),
                                    ]);
                                    let hdrs_c = [
                                        ("Authorization", auth_c.as_str()),
                                        ("X-Atri-Device-Id", ident_c.device_id.as_str()),
                                        ("X-Atri-Device-Key", ident_c.device_key.as_str()),
                                        ("X-Atri-Hw-Hash", ident_c.hw_hash.as_str()),
                                    ];
                                    let _ = crate::https::request_json(
                                        &reply_url,
                                        Some(&reply_body),
                                        &hdrs_c,
                                        ca_c.as_deref(),
                                        10,
                                        256 * 1024,
                                        None,
                                    );
                                });
                            } else {
                                // Heavy/network commands run on a background thread so /poll stays responsive
                                thread::spawn(move || {
                                    let reply = match process_command(&cmd_payload) {
                                        Ok(r) => r,
                                        Err(e) => obj(vec![
                                            ("type", Json::Str("error".into())),
                                            ("error", Json::Str(e)),
                                        ]),
                                    };
                                    let reply_url = format!("{base_c}/relay/v1/device/{}/reply", ident_c.device_id);
                                    let reply_body = obj(vec![
                                        ("cmd_id", Json::Str(cmd_id)),
                                        ("reply", reply),
                                    ]);
                                    let hdrs_c = [
                                        ("Authorization", auth_c.as_str()),
                                        ("X-Atri-Device-Id", ident_c.device_id.as_str()),
                                        ("X-Atri-Device-Key", ident_c.device_key.as_str()),
                                        ("X-Atri-Hw-Hash", ident_c.hw_hash.as_str()),
                                    ];
                                    let _ = crate::https::request_json(
                                        &reply_url,
                                        Some(&reply_body),
                                        &hdrs_c,
                                        ca_c.as_deref(),
                                        10,
                                        256 * 1024,
                                        None,
                                    );
                                });
                            }
                        }
                    }
                }
                Err(_) => {
                    thread::sleep(Duration::from_millis(500));
                }
            }
        }
    });
}


fn parse_hci0_bdaddr(hciconfig_out: &str) -> Option<[u8; 6]> {
    for line in hciconfig_out.lines() {
        if let Some(rest) = line.split("BD Address:").nth(1) {
            let mac_str = rest.trim().split_whitespace().next()?;
            let parts: Vec<&str> = mac_str.split(':').collect();
            if parts.len() == 6 {
                let mut out = [0u8; 6];
                for (i, part) in parts.iter().enumerate() {
                    out[i] = u8::from_str_radix(part, 16).ok()?;
                }
                return Some(out);
            }
        }
    }
    None
}

fn build_stealth_ble_adv_payload(bdaddr: [u8; 6], wifi_connected: bool, has_paired: bool) -> [u8; 32] {
    // AD1: Flags = 0x04 (BR/EDR Not Supported, NOT LE General/Limited Discoverable -> hidden from phone BT settings!)
    // AD2: Manufacturer Specific Data (0xFF), Company ID 0xA7E1 (LE: E1 A7), Magic "ATRI", ver=1, model=0x53, flags, 6-byte Classic MAC
    let mut flags: u8 = 0;
    if wifi_connected { flags |= 0x01; }
    if has_paired { flags |= 0x02; }
    let ad: [u8; 20] = [
        0x02, 0x01, 0x04,
        0x10, 0xFF, 0xE1, 0xA7,
        b'A', b'T', b'R', b'I',
        0x01, 0x53, flags,
        bdaddr[0], bdaddr[1], bdaddr[2], bdaddr[3], bdaddr[4], bdaddr[5],
    ];
    let mut cmd_data = [0u8; 32];
    cmd_data[0] = ad.len() as u8;
    cmd_data[1..1 + ad.len()].copy_from_slice(&ad);
    cmd_data
}

fn configure_stealth_ble_beacon_once() -> bool {
    let out = match Command::new("hciconfig").arg("hci0").output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        _ => return false,
    };
    if !out.split_whitespace().any(|w| w == "UP") {
        let _ = Command::new("hciconfig").args(["hci0", "up"]).status();
        return false;
    }
    let bdaddr = match parse_hci0_bdaddr(&out) {
        Some(b) => b,
        None => return false,
    };
    // Ensure connectable by MAC (pscan) without making Classic BT visible (no iscan)
    if !out.split_whitespace().any(|w| w == "PSCAN") {
        let _ = Command::new("hciconfig").args(["hci0", "pscan"]).status();
    }
    let wifi_connected = Command::new("ip")
        .args(["-4", "addr", "show", "wlan0"])
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("inet "));
    let has_paired = fs::read_to_string(BT_PAIRED_FILE)
        .ok()
        .is_some_and(|t| t.lines().any(|l| is_mac(l.trim())));

    let payload = build_stealth_ble_adv_payload(bdaddr, wifi_connected, has_paired);
    let mut data_args: Vec<String> = vec!["-i".into(), "hci0".into(), "cmd".into(), "0x08".into(), "0x0008".into()];
    for b in payload {
        data_args.push(format!("{:02x}", b));
    }

    // 1. Disable advertising before updating parameters/data
    let _ = Command::new("hcitool").args(["-i", "hci0", "cmd", "0x08", "0x000a", "00"]).output();
    // 2. Set LE Advertising Parameters: 250ms..400ms, ADV_NONCONN_IND (0x03) -> silent beacon, no BT label shown!
    let _ = Command::new("hcitool")
        .args(["-i", "hci0", "cmd", "0x08", "0x0006", "a0", "01", "80", "02", "03", "00", "00", "00", "00", "00", "00", "00", "00", "07", "00"])
        .output();
    // 3. Set LE Advertising Data (no Local Name, only AtriOS Manufacturer Data)
    let ok_data = Command::new("hcitool")
        .args(&data_args)
        .output()
        .is_ok_and(|o| o.status.success());
    // 4. Enable LE Advertising
    let ok_en = Command::new("hcitool")
        .args(["-i", "hci0", "cmd", "0x08", "0x000a", "01"])
        .output()
        .is_ok_and(|o| o.status.success());
    ok_data && ok_en
}

fn is_initial_setup_done() -> bool {
    if Path::new(SETUP_DONE_FILE).exists() {
        return true;
    }
    if fs::read_to_string(BT_PAIRED_FILE)
        .ok()
        .is_some_and(|t| t.lines().any(|l| is_mac(l.trim())))
    {
        return true;
    }
    let wifi_configured = fs::read_to_string("/etc/wpa_supplicant.conf")
        .ok()
        .is_some_and(|t| t.contains("ssid="));
    if wifi_configured {
        return true;
    }
    let wifi_up = Command::new("ip")
        .args(["-4", "addr", "show", "wlan0"])
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("inet "));
    wifi_up
}

fn disable_stealth_ble_beacon() {
    let _ = Command::new("hcitool")
        .args(["-i", "hci0", "cmd", "0x08", "0x000a", "00"])
        .output();
}

fn mark_initial_setup_done() {
    if !Path::new(SETUP_DONE_FILE).exists() {
        let _ = fs::create_dir_all("/var/lib/atrios");
        let _ = fs::write(SETUP_DONE_FILE, b"1
");
    }
    disable_stealth_ble_beacon();
}

fn spawn_stealth_ble_beacon() {
    thread::spawn(|| {
        let mut beacon_active = false;
        let mut logged_disabled = false;
        loop {
            if is_initial_setup_done() {
                if beacon_active || !logged_disabled {
                    disable_stealth_ble_beacon();
                    beacon_active = false;
                    logged_disabled = true;
                    eprintln!("[bt-control] initial setup complete; stealth BLE beacon disabled (say 'Атри, включи блютуз' for BT speaker mode)");
                }
                thread::sleep(Duration::from_secs(60));
                continue;
            }
            logged_disabled = false;
            let ok = configure_stealth_ble_beacon_once();
            if ok && !beacon_active {
                eprintln!("[bt-control] stealth BLE provisioning beacon active for initial setup (hidden from system BT list)");
                beacon_active = true;
            }
            thread::sleep(Duration::from_secs(if ok { 45 } else { 5 }));
        }
    });
}

fn spawn_alarm_watcher() {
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

pub fn run(_args: &[String]) -> i32 {
    spawn_alarm_watcher();
    crate::ymusic::ensure_daemon_if_logged_in();
    spawn_wifi_relay_worker();
    spawn_stealth_ble_beacon();
    let server_fd = unsafe { socket(AF_BLUETOOTH, SOCK_STREAM, BTPROTO_RFCOMM) };
    if server_fd < 0 {
        eprintln!("[bt-control] RFCOMM socket failed: {}", std::io::Error::last_os_error());
        return 1;
    }
    let one: c_int = 1;
    let sec = [2u8, 0u8];
    unsafe {
        setsockopt(server_fd, SOL_SOCKET, SO_REUSEADDR, &one as *const c_int as *const c_void, 4);
        setsockopt(server_fd, SOL_BLUETOOTH, BT_SECURITY, sec.as_ptr() as *const c_void, 2);
    }
    let addr = SockAddrRc {
        rc_family: AF_BLUETOOTH as u16,
        rc_bdaddr: [0u8; 6],
        rc_channel: RFCOMM_PORT,
        _pad: 0,
    };
    if unsafe {
        bind(
            server_fd,
            &addr as *const SockAddrRc as *const c_void,
            std::mem::size_of::<SockAddrRc>() as u32,
        )
    } != 0
    {
        eprintln!("[bt-control] RFCOMM bind failed: {}", std::io::Error::last_os_error());
        unsafe { close(server_fd) };
        return 1;
    }
    unsafe { listen(server_fd, MAX_CLIENTS as c_int) };
    println!("[bt-control] Listening for Android App connections on Bluetooth RFCOMM channel {RFCOMM_PORT}...");

    loop {
        let mut peer = SockAddrRc { rc_family: 0, rc_bdaddr: [0; 6], rc_channel: 0, _pad: 0 };
        let mut plen = std::mem::size_of::<SockAddrRc>() as u32;
        let client_fd = unsafe { accept(server_fd, &mut peer as *mut SockAddrRc as *mut c_void, &mut plen) };
        if client_fd < 0 {
            thread::sleep(Duration::from_secs(1));
            continue;
        }
        let mac = format!(
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            peer.rc_bdaddr[5], peer.rc_bdaddr[4], peer.rc_bdaddr[3],
            peer.rc_bdaddr[2], peer.rc_bdaddr[1], peer.rc_bdaddr[0]
        );
        let priv_info = get_bt_privacy();
        let auth = priv_info.paired_devices.contains(&mac);
        let slot_ok = {
            let mut c = CLIENT_COUNT.lock().unwrap();
            if auth && *c < MAX_CLIENTS {
                *c += 1;
                true
            } else {
                false
            }
        };
        if !slot_ok {
            unsafe { close(client_fd) };
            continue;
        }
        thread::spawn(move || {
            handle_client(client_fd, mac);
            let mut c = CLIENT_COUNT.lock().unwrap();
            *c = c.saturating_sub(1);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_output_truncation_preserves_utf8_boundaries() {
        let mut text = format!("{}€tail", "a".repeat(13_999));
        truncate_utf8(&mut text, 14_000);
        assert_eq!(text.len(), 13_999);
        assert!(text.is_char_boundary(text.len()));
    }

    #[test]
    fn ble_ota_status_and_device_command_validation() {
        let resp = process_command(&Json::parse(r#"{"cmd":"ota_status"}"#).unwrap()).unwrap();
        assert_eq!(resp.get_str("type"), Some("ota_status"));
        assert_eq!(resp.get("success").and_then(|v| v.as_bool()), Some(true));
        let ota = resp.get("ota").expect("ota object present");
        assert!(ota.get_str("state").is_some());
        assert!(ota.get_str("current_version").is_some());
        assert!(ota.get("update_available").and_then(|v| v.as_bool()).is_some());

        let st = process_command(&Json::parse(r#"{"cmd":"get_status"}"#).unwrap()).unwrap();
        assert_eq!(st.get_str("type"), Some("status"));
        assert!(st.get("ota").is_some());
        assert!(st.get("ymusic").is_some());
        let ym_resp = process_command(&Json::parse(r#"{"cmd":"ymusic_status"}"#).unwrap()).unwrap();
        assert_eq!(ym_resp.get_str("type"), Some("ymusic_status"));
        assert_eq!(ym_resp.get("success").and_then(|v| v.as_bool()), Some(true));
        let ym = ym_resp.get("ymusic").expect("ymusic object present");
        assert!(ym.get_str("state").is_some());
        assert!(ym.get("logged_in").and_then(|v| v.as_bool()).is_some());

        assert!(valid_timezone_name("Europe/Moscow"));
        assert!(valid_timezone_name("UTC"));
        assert!(valid_timezone_name("Etc/GMT+3"));
        assert!(!valid_timezone_name("../etc/passwd"));
        assert!(!valid_timezone_name("/Europe/Moscow"));
        assert!(!valid_timezone_name(""));

        assert!(process_command(&Json::parse(r#"{"cmd":"set_timezone","tz":"../bad"}"#).unwrap()).is_err());
        assert!(process_command(&Json::parse(r#"{"cmd":"set_timer","secs":0}"#).unwrap()).is_err());
        assert!(process_command(&Json::parse(r#"{"cmd":"set_alarm","hour":25,"minute":0}"#).unwrap()).is_err());
    }

    #[test]
    fn stealth_ble_beacon_payload_encodes_mac_without_name() {
        let sample = "hci0:\tType: Primary  Bus: UART\n\tBD Address: AA:BB:CC:DD:EE:FF  ACL MTU: 1021:8\n\tUP RUNNING PSCAN\n";
        let mac = parse_hci0_bdaddr(sample).expect("bdaddr parsed");
        assert_eq!(mac, [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF]);
        let payload = build_stealth_ble_adv_payload(mac, true, false);
        assert_eq!(payload[0], 20);
        // Flags AD: 0x04 (not discoverable)
        assert_eq!(&payload[1..4], &[0x02, 0x01, 0x04]);
        // Manufacturer Specific Data AD: len=15, type=0xFF, company=0xA7E1 (LE), magic="ATRI"
        assert_eq!(&payload[4..12], &[0x10, 0xFF, 0xE1, 0xA7, b'A', b'T', b'R', b'I']);
        assert_eq!(payload[12], 0x01); // version
        assert_eq!(payload[13], 0x53); // model yndxsttion53
        assert_eq!(payload[14], 0x01); // wifi_connected=true, has_paired=false
        assert_eq!(&payload[15..21], &mac);
    }

    #[test]
    fn timers_and_alarms_persistence() {
        let dir = std::env::temp_dir().join(format!("atrios-bt-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let tfile = dir.join("timers.json");
        let now = 1_700_000_000i64;
        let tlist = vec![obj(vec![
            ("id", Json::Num(1.0)),
            ("fire_at", Json::Num((now + 300) as f64)),
            ("total_secs", Json::Num(300.0)),
        ])];
        save_timers_at(&tfile, &tlist);
        let loaded_t = timers_json_at(&tfile, now + 10);
        assert_eq!(loaded_t.len(), 1);
        assert_eq!(loaded_t[0].get("remaining_secs").and_then(|v| v.as_i64()), Some(290));

        let afile = dir.join("alarms.json");
        let alist = vec![obj(vec![
            ("id", Json::Num(1.0)),
            ("hour", Json::Num(7.0)),
            ("minute", Json::Num(30.0)),
            ("enabled", Json::Bool(true)),
        ])];
        save_alarms_at(&afile, &alist);
        let loaded_a = alarms_json_at(&afile);
        assert_eq!(loaded_a.len(), 1);
        assert_eq!(loaded_a[0].get("hour").and_then(|v| v.as_i64()), Some(7));
        assert_eq!(loaded_a[0].get("minute").and_then(|v| v.as_i64()), Some(30));

        let _ = fs::remove_dir_all(&dir);
    }
}
