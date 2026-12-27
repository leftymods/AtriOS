use std::fs;
use std::thread;
use std::time::Duration;

use crate::bt_control::{
    build_status_payload, get_buttons_state, get_current_volume, process_command, read_eq_info,
    write_bt_privacy, ROOM_FILE,
};
use crate::json::{obj, Json};

pub(crate) fn device_relay_id() -> String {
    crate::hardware::device_identity().device_id
}

pub(crate) fn spawn_wifi_relay_realtime_push() {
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

pub(crate) fn spawn_wifi_relay_worker() {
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


