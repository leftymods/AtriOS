use std::fs;
use std::os::unix::net::UnixDatagram;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::ws::{WsFrame, WssClient};
use crate::json::{obj, Json};
use crate::ymusic::{format_cover_url, load_auth, position_at, read_status, write_status, YMusicStatus, YMUSIC_CMD_SOCK};

const YNISON_REDIRECT_URL: &str =
    "wss://ynison.music.yandex.ru/redirector.YnisonRedirectService/GetRedirectToYnison";
const YNISON_STATE_PATH: &str = "/ynison_state.YnisonStateService/PutYnisonState";
const YNISON_ORIGIN: &str = "https://music.yandex.ru";
const YNISON_APP_NAME: &str = "AtriStation";
const YNISON_APP_VERSION: &str = "1.15.2";
const YNISON_DEVICE_ID_FILE: &str = "/var/lib/atrios/ynison_device_id";
pub const YNISON_ENABLED_FILE: &str = "/var/lib/atrios/ynison_enabled";
pub const YNISON_LOCAL_PLAY_FILE: &str = "/var/run/atrios/ymusic_local_play";

pub fn mark_local_playback() {
    let _ = fs::create_dir_all("/var/run/atrios");
    let _ = fs::write(YNISON_LOCAL_PLAY_FILE, format!("{}\n", now_ms()));
}

pub fn clear_local_playback() {
    let _ = fs::remove_file(YNISON_LOCAL_PLAY_FILE);
}

fn read_local_playback_ms() -> i64 {
    fs::read_to_string(YNISON_LOCAL_PLAY_FILE)
        .ok()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .unwrap_or(0)
}

pub fn should_ignore_ynison_for_local(local_ms: i64, last_remote_session_ms: i64) -> bool {
    local_ms > 0 && local_ms > last_remote_session_ms
}

pub fn is_fresh_remote_handoff(
    local_ms: i64,
    q_ts: i64,
    status_ts: i64,
    queue_author: &str,
    status_author: &str,
    device_id: &str,
) -> bool {
    let remote_q = !queue_author.is_empty() && queue_author != device_id && q_ts > local_ms + 300;
    let remote_s = !status_author.is_empty() && status_author != device_id && status_ts > local_ms + 300;
    remote_q || remote_s
}

static PENDING_REMOTE_VOL: AtomicI32 = AtomicI32::new(-1);

fn protocol_ms(value: &Json) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}

fn current_queue_track(queue: &Json) -> Option<&str> {
    let index = usize::try_from(protocol_ms(queue.get("current_playable_index")?)?).ok()?;
    queue.get("playable_list")?.as_arr()?.get(index)?.get_str("playable_id")
}

fn remote_seek_target(
    local: &YMusicStatus, remote_track: &str, progress_ms: i64, now: i64, first_update: bool,
) -> Option<i64> {
    if local.track_id.is_empty()
        || local.track_id != remote_track
        || local.duration_ms <= 0
        || !matches!(local.state.as_str(), "playing" | "paused" | "loading")
        || progress_ms < 0
    {
        return None;
    }
    let local_progress = position_at(local, now);
    // The first status can arrive as playback is handed to the speaker (ignore near-start drift,
    // but still allow explicit seeks back to 0 ms or further into the track).
    if first_update
        && progress_ms > 0
        && local.position_ms == 0
        && local_progress < 6000
        && progress_ms <= 6000
    {
        return None;
    }
    let target = progress_ms.min(local.duration_ms.saturating_sub(1));
    (target.abs_diff(local_progress) >= 1000).then_some(target)
}

fn is_stale_remote_queue(
    queue_author: &str,
    device_id: &str,
    q_ts: i64,
    last_remote_queue_ts: i64,
) -> bool {
    queue_author == device_id
        || (q_ts > 0 && last_remote_queue_ts > 0 && q_ts < last_remote_queue_ts)
}

pub fn is_ynison_enabled() -> bool {
    match fs::read_to_string(YNISON_ENABLED_FILE) {
        Ok(s) => !matches!(s.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no"),
        Err(_) => true,
    }
}

pub fn set_ynison_enabled(enabled: bool) {
    let _ = fs::create_dir_all("/var/lib/atrios");
    let _ = fs::write(YNISON_ENABLED_FILE, if enabled { "1\n" } else { "0\n" });
}

static RID_SEQ: AtomicU64 = AtomicU64::new(1);

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn next_version_str() -> String {
    let n = RID_SEQ.fetch_add(1, Ordering::SeqCst);
    let ts = (now_ms() as u64).wrapping_mul(1000).wrapping_add(n & 0x3FF);
    ts.to_string()
}

fn next_rid() -> String {
    let n = RID_SEQ.fetch_add(1, Ordering::SeqCst);
    let t = now_ms() as u64;
    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        (t >> 16) as u32,
        (t & 0xFFFF) as u16,
        (n & 0x0FFF) as u16,
        ((t ^ n) & 0x0FFF) as u16,
        t.wrapping_mul(6364136223846793005).wrapping_add(n) & 0xFFFF_FFFF_FFFF
    )
}

fn ynison_device_id() -> String {
    if let Ok(s) = fs::read_to_string(YNISON_DEVICE_ID_FILE) {
        let trimmed = s.trim();
        if trimmed.len() >= 12 {
            return trimmed.to_string();
        }
    }
    let hw = crate::hardware::device_identity();
    let base = format!("atrios-ynison-{}", hw.device_id);
    let mut id = crate::ymusic::md5_hex(base.as_bytes());
    id.truncate(16);
    let _ = fs::create_dir_all("/var/lib/atrios");
    let _ = fs::write(YNISON_DEVICE_ID_FILE, format!("{id}\n"));
    id
}

fn build_ws_protocol(device_id: &str, ticket: Option<&str>, session_id: Option<&str>) -> String {
    let dev_info = obj(vec![
        ("app_name", Json::Str(YNISON_APP_NAME.into())),
        ("app_version", Json::Str(YNISON_APP_VERSION.into())),
        ("type", Json::Num(1.0)),
    ])
    .to_string_compact();
    let mut fields = vec![
        ("Ynison-Device-Id", Json::Str(device_id.into())),
        ("Ynison-Device-Info", Json::Str(dev_info)),
    ];
    if let Some(t) = ticket {
        fields.push(("Ynison-Redirect-Ticket", Json::Str(t.into())));
    }
    if let Some(s) = session_id {
        fields.push(("Ynison-Session-Id", Json::Str(s.into())));
    }
    format!("Bearer, v2, {}", obj(fields).to_string_compact())
}

fn make_version_block(device_id: &str) -> Json {
    obj(vec![
        ("device_id", Json::Str(device_id.into())),
        ("version", Json::Str(next_version_str())),
        ("timestamp_ms", Json::Str(now_ms().to_string())),
    ])
}

fn build_device_block(device_id: &str, vol_0_1: f64) -> Json {
    obj(vec![
        (
            "info",
            obj(vec![
                ("device_id", Json::Str(device_id.into())),
                ("title", Json::Str("AtriStation".into())),
                ("type", Json::Str("WEB".into())),
                ("app_name", Json::Str(YNISON_APP_NAME.into())),
                ("app_version", Json::Str(YNISON_APP_VERSION.into())),
            ]),
        ),
        (
            "capabilities",
            obj(vec![
                ("can_be_player", Json::Bool(true)),
                ("can_be_remote_controller", Json::Bool(false)),
                ("volume_granularity", Json::Num(100.0)),
            ]),
        ),
        (
            "volume_info",
            obj(vec![("volume", Json::Num(vol_0_1.clamp(0.0, 1.0)))]),
        ),
    ])
}

fn build_initial_full_state(device_id: &str, vol_0_1: f64) -> String {
    let player_state = obj(vec![
        (
            "status",
            obj(vec![
                ("paused", Json::Bool(true)),
                ("duration_ms", Json::Str("0".into())),
                ("progress_ms", Json::Str("0".into())),
                ("playback_speed", Json::Num(1.0)),
                ("version", make_version_block(device_id)),
            ]),
        ),
        (
            "player_queue",
            obj(vec![
                ("current_playable_index", Json::Num(-1.0)),
                ("entity_id", Json::Str(String::new())),
                ("entity_type", Json::Str("VARIOUS".into())),
                ("playable_list", Json::Arr(Vec::new())),
                ("options", obj(vec![("repeat_mode", Json::Str("NONE".into()))])),
                ("entity_context", Json::Str("BASED_ON_ENTITY_BY_DEFAULT".into())),
                ("version", make_version_block(device_id)),
                ("from_optional", Json::Str(String::new())),
            ]),
        ),
    ]);
    obj(vec![
        (
            "update_full_state",
            obj(vec![
                ("player_state", player_state),
                ("device", build_device_block(device_id, vol_0_1)),
                ("is_currently_active", Json::Bool(false)),
            ]),
        ),
        ("rid", Json::Str(next_rid())),
        ("player_action_timestamp_ms", Json::Str(now_ms().to_string())),
        (
            "activity_interception_type",
            Json::Str("DO_NOT_INTERCEPT_BY_DEFAULT".into()),
        ),
    ])
    .to_string_compact()
}

fn build_playing_status_msg(
    device_id: &str,
    paused: bool,
    progress_ms: i64,
    duration_ms: i64,
) -> String {
    obj(vec![
        (
            "update_playing_status",
            obj(vec![(
                "playing_status",
                obj(vec![
                    ("paused", Json::Bool(paused)),
                    ("duration_ms", Json::Str(duration_ms.max(0).to_string())),
                    ("progress_ms", Json::Str(progress_ms.max(0).to_string())),
                    ("playback_speed", Json::Num(1.0)),
                    ("version", make_version_block(device_id)),
                ]),
            )]),
        ),
        ("rid", Json::Str(next_rid())),
        ("player_action_timestamp_ms", Json::Str(now_ms().to_string())),
        (
            "activity_interception_type",
            Json::Str("DO_NOT_INTERCEPT_BY_DEFAULT".into()),
        ),
    ])
    .to_string_compact()
}

fn build_volume_info_msg(device_id: &str, vol_0_1: f64) -> String {
    obj(vec![
        (
            "update_volume_info",
            obj(vec![
                ("device_id", Json::Str(device_id.into())),
                (
                    "volume_info",
                    obj(vec![
                        ("volume", Json::Num(vol_0_1.clamp(0.0, 1.0))),
                        ("version", make_version_block(device_id)),
                    ]),
                ),
            ]),
        ),
        ("rid", Json::Str(next_rid())),
        ("player_action_timestamp_ms", Json::Str(now_ms().to_string())),
        (
            "activity_interception_type",
            Json::Str("DO_NOT_INTERCEPT_BY_DEFAULT".into()),
        ),
    ])
    .to_string_compact()
}

fn build_hybrid_full_state(device_id: &str, vol_0_1: f64, st: &YMusicStatus, claim_active: bool) -> String {
    let paused = st.state != "playing" && st.state != "loading";
    let pos = if !paused && st.started_ts > 0 {
        st.position_ms + (now_ms() - st.started_ts).max(0)
    } else {
        st.position_ms
    };
    let ids: Vec<String> = if !st.queue_ids.is_empty() {
        st.queue_ids.clone()
    } else if !st.track_id.is_empty() {
        vec![st.track_id.clone()]
    } else {
        Vec::new()
    };
    let cur_idx: i64 = if ids.is_empty() {
        -1
    } else {
        st.queue_index.min(ids.len().saturating_sub(1)) as i64
    };
    let playables: Vec<Json> = ids
        .iter()
        .enumerate()
        .map(|(i, tid)| {
            let mut f = vec![
                ("playable_id", Json::Str(tid.clone())),
                ("playable_type", Json::Str("TRACK".into())),
                ("from", Json::Str("AtriOS-speaker".into())),
            ];
            if let Some(aid) = st.queue_album_ids.get(i) {
                if !aid.is_empty() {
                    f.push(("album_id_optional", Json::Str(aid.clone())));
                }
            }
            if i as i64 == cur_idx {
                if !st.title.is_empty() {
                    f.push(("title", Json::Str(st.title.clone())));
                }
                if !st.cover_url.is_empty() {
                    f.push(("cover_url_optional", Json::Str(st.cover_url.clone())));
                }
            }
            obj(f)
        })
        .collect::<Vec<Json>>();
    let (entity_type, entity_id) = match st.mode.as_str() {
        "wave" => ("RADIO", "user:onyourwave".to_string()),
        "station" => ("RADIO", "user:onyourwave".to_string()),
        "likes" if st.uid > 0 => ("PLAYLIST", format!("{}:3", st.uid)),
        "playlist" => ("PLAYLIST", String::new()),
        "album" => ("ALBUM", st.queue_album_ids.get(st.queue_index).cloned().unwrap_or_default()),
        _ => ("VARIOUS", String::new()),
    };
    let repeat_mode = if st.repeat { "ONE" } else { "NONE" };
    let player_state = obj(vec![
        (
            "status",
            obj(vec![
                ("paused", Json::Bool(paused)),
                ("duration_ms", Json::Str(st.duration_ms.max(0).to_string())),
                ("progress_ms", Json::Str(pos.max(0).to_string())),
                ("playback_speed", Json::Num(1.0)),
                ("version", make_version_block(device_id)),
            ]),
        ),
        (
            "player_queue",
            obj(vec![
                ("current_playable_index", Json::Num(cur_idx as f64)),
                ("entity_id", Json::Str(entity_id)),
                ("entity_type", Json::Str(entity_type.into())),
                ("playable_list", Json::Arr(playables)),
                ("options", obj(vec![("repeat_mode", Json::Str(repeat_mode.into()))])),
                ("entity_context", Json::Str("BASED_ON_ENTITY_BY_DEFAULT".into())),
                ("version", make_version_block(device_id)),
                ("from_optional", Json::Str("AtriOS-speaker".into())),
            ]),
        ),
    ]);
    let interception = if claim_active {
        "INTERCEPT_IF_NO_ONE_ACTIVE"
    } else {
        "DO_NOT_INTERCEPT_BY_DEFAULT"
    };
    obj(vec![
        (
            "update_full_state",
            obj(vec![
                ("player_state", player_state),
                ("device", build_device_block(device_id, vol_0_1)),
                ("is_currently_active", Json::Bool(claim_active)),
            ]),
        ),
        ("rid", Json::Str(next_rid())),
        ("player_action_timestamp_ms", Json::Str(now_ms().to_string())),
        ("activity_interception_type", Json::Str(interception.into())),
    ])
    .to_string_compact()
}

fn build_player_state_index_update(
    device_id: &str,
    server_queue: &Json,
    new_idx: usize,
    paused: bool,
    progress_ms: i64,
    duration_ms: i64,
) -> String {
    let mut q_map = match server_queue {
        Json::Obj(m) => m.clone(),
        _ => std::collections::BTreeMap::new(),
    };
    q_map.insert("current_playable_index".to_string(), Json::Num(new_idx as f64));
    q_map.insert("version".to_string(), make_version_block(device_id));
    let player_state = obj(vec![
        (
            "status",
            obj(vec![
                ("paused", Json::Bool(paused)),
                ("duration_ms", Json::Str(duration_ms.max(0).to_string())),
                ("progress_ms", Json::Str(progress_ms.max(0).to_string())),
                ("playback_speed", Json::Num(1.0)),
                ("version", make_version_block(device_id)),
            ]),
        ),
        ("player_queue", Json::Obj(q_map)),
    ]);
    obj(vec![
        (
            "update_player_state",
            obj(vec![("player_state", player_state)]),
        ),
        ("rid", Json::Str(next_rid())),
        ("player_action_timestamp_ms", Json::Str(now_ms().to_string())),
        (
            "activity_interception_type",
            Json::Str("DO_NOT_INTERCEPT_BY_DEFAULT".into()),
        ),
    ])
    .to_string_compact()
}

fn find_track_index_in_queue(server_queue: &Json, track_id: &str) -> Option<usize> {
    let arr = server_queue.get("playable_list")?.as_arr()?;
    arr.iter()
        .position(|item| item.get_str("playable_id").map(|s| s.trim() == track_id).unwrap_or(false))
}

fn server_queue_tracks_ahead(server_queue: &Json, track_id: &str) -> Option<(usize, usize)> {
    let arr = server_queue.get("playable_list")?.as_arr()?;
    let idx = arr
        .iter()
        .position(|item| item.get_str("playable_id").map(|s| s.trim() == track_id).unwrap_or(false))?;
    Some((idx, arr.len().saturating_sub(idx + 1)))
}

fn build_extended_server_queue_update(
    device_id: &str,
    server_queue: &Json,
    st: &YMusicStatus,
    paused: bool,
    progress_ms: i64,
) -> Option<(String, Json, usize)> {
    let mut q_map = match server_queue {
        Json::Obj(m) => m.clone(),
        _ => return None,
    };
    let mut playables = server_queue
        .get("playable_list")
        .and_then(|v| v.as_arr())
        .map(|s| s.to_vec())
        .unwrap_or_default();
    let mut existing: std::collections::HashSet<String> = playables
        .iter()
        .filter_map(|item| item.get_str("playable_id").map(|s| s.trim().to_string()))
        .collect();
    let mut added = 0usize;
    for (i, tid) in st.queue_ids.iter().enumerate() {
        if tid.is_empty() || existing.contains(tid) {
            continue;
        }
        let mut f = vec![
            ("playable_id", Json::Str(tid.clone())),
            ("playable_type", Json::Str("TRACK".into())),
            ("from", Json::Str("AtriOS-speaker".into())),
        ];
        if let Some(aid) = st.queue_album_ids.get(i) {
            if !aid.is_empty() {
                f.push(("album_id_optional", Json::Str(aid.clone())));
            }
        }
        playables.push(obj(f));
        existing.insert(tid.clone());
        added += 1;
    }
    if added == 0 {
        return None;
    }
    // Keep server queue bounded (trim old history if > 60 items)
    let cur_idx = playables
        .iter()
        .position(|item| item.get_str("playable_id").map(|s| s.trim() == st.track_id).unwrap_or(false))?;
    let (final_list, final_idx) = if playables.len() > 60 && cur_idx > 10 {
        let drop_n = cur_idx - 10;
        (playables.split_off(drop_n), 10)
    } else {
        (playables, cur_idx)
    };
    q_map.insert("playable_list".to_string(), Json::Arr(final_list));
    q_map.insert("current_playable_index".to_string(), Json::Num(final_idx as f64));
    q_map.insert("version".to_string(), make_version_block(device_id));
    let updated_q = Json::Obj(q_map);
    let player_state = obj(vec![
        (
            "status",
            obj(vec![
                ("paused", Json::Bool(paused)),
                ("duration_ms", Json::Str(st.duration_ms.max(0).to_string())),
                ("progress_ms", Json::Str(progress_ms.max(0).to_string())),
                ("playback_speed", Json::Num(1.0)),
                ("version", make_version_block(device_id)),
            ]),
        ),
        ("player_queue", updated_q.clone()),
    ]);
    let msg = obj(vec![
        (
            "update_player_state",
            obj(vec![("player_state", player_state)]),
        ),
        ("rid", Json::Str(next_rid())),
        ("player_action_timestamp_ms", Json::Str(now_ms().to_string())),
        (
            "activity_interception_type",
            Json::Str("DO_NOT_INTERCEPT_BY_DEFAULT".into()),
        ),
    ])
    .to_string_compact();
    Some((msg, updated_q, final_idx))
}

fn send_ymusic_cmd(cmd: &str) {
    if let Ok(sock) = UnixDatagram::unbound() {
        let _ = sock.send_to(cmd.as_bytes(), YMUSIC_CMD_SOCK);
    }
}

struct RemotePlayableMeta {
    title: String,
    artist: String,
    album: String,
    cover_url: String,
    duration_ms: i64,
}

fn extract_playable_meta(queue: &Json, idx: usize) -> Option<RemotePlayableMeta> {
    let item = queue.get("playable_list")?.as_arr()?.get(idx)?;
    let title = item.get_str("title").unwrap_or("").trim().to_string();
    let cover_url = format_cover_url(
        item.get_str("cover_url_optional")
            .or_else(|| item.get_str("cover_uri"))
            .or_else(|| item.get_str("cover_url")),
    );
    let artist = item
        .get_str("artist")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let names: Vec<&str> = item
                .get("artists")?
                .as_arr()?
                .iter()
                .filter_map(|a| a.get_str("name").map(str::trim).filter(|s| !s.is_empty()))
                .collect();
            (!names.is_empty()).then(|| names.join(", "))
        })
        .unwrap_or_default();
    let album = item
        .get_str("album")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            item.get("albums")?
                .as_arr()?
                .first()?
                .get_str("title")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default();
    let duration_ms = item
        .get("duration_ms")
        .and_then(protocol_ms)
        .unwrap_or(0)
        .max(0);
    Some(RemotePlayableMeta {
        title,
        artist,
        album,
        cover_url,
        duration_ms,
    })
}

fn apply_remote_status_to(
    st: &mut YMusicStatus,
    queue: Option<&Json>,
    status: Option<&Json>,
    remote_track_id: Option<&str>,
    cur_idx: Option<usize>,
    paused: bool,
    mode_hint: Option<&str>,
    now: i64,
) {
    let mut track_changed = false;
    let resolved_idx = cur_idx.or_else(|| {
        queue.and_then(|q| {
            let idx = q.get("current_playable_index").and_then(protocol_ms)?;
            (idx >= 0).then_some(idx as usize)
        })
    });
    if let Some(tid) = remote_track_id.map(str::trim).filter(|s| !s.is_empty()) {
        if st.track_id != tid {
            track_changed = true;
            st.track_id = tid.to_string();
            st.position_ms = 0;
            st.started_ts = 0;
            st.error = None;
            st.title.clear();
            st.artist.clear();
            st.album.clear();
            st.cover_url.clear();
        }
        if let Some(idx) = resolved_idx {
            st.queue_index = idx;
        }
    }
    if let (Some(q), Some(idx)) = (queue, resolved_idx) {
        if let Some(meta) = extract_playable_meta(q, idx) {
            if track_changed || (st.title.is_empty() && !meta.title.is_empty()) {
                st.title = meta.title;
            }
            if track_changed || (st.artist.is_empty() && !meta.artist.is_empty()) {
                st.artist = meta.artist;
            }
            if track_changed || (st.album.is_empty() && !meta.album.is_empty()) {
                st.album = meta.album;
            }
            if track_changed || (st.cover_url.is_empty() && !meta.cover_url.is_empty()) {
                st.cover_url = meta.cover_url;
            }
            if meta.duration_ms > 0 && (track_changed || st.duration_ms <= 0) {
                st.duration_ms = meta.duration_ms;
            }
        }
    }
    if let Some(dur) = status
        .and_then(|s| s.get("duration_ms"))
        .and_then(protocol_ms)
        .filter(|&d| d > 0)
    {
        st.duration_ms = dur;
    }
    if let Some(m) = mode_hint.map(str::trim).filter(|s| !s.is_empty()) {
        st.mode = m.to_string();
    }
    if let Some(progress) = status
        .and_then(|s| s.get("progress_ms"))
        .and_then(protocol_ms)
        .filter(|&p| p >= 0)
    {
        if track_changed || paused {
            st.position_ms = if st.duration_ms > 0 {
                progress.min(st.duration_ms)
            } else {
                progress
            };
        }
    }
    if paused {
        if !track_changed && st.started_ts > 0 {
            st.position_ms = position_at(st, now);
        }
        st.started_ts = 0;
        st.state = "paused".into();
    } else {
        if track_changed || st.state != "playing" || st.started_ts <= 0 {
            st.started_ts = now;
        }
        st.state = "playing".into();
    }
}

fn apply_remote_status_snapshot(
    queue: Option<&Json>,
    status: Option<&Json>,
    remote_track_id: Option<&str>,
    cur_idx: Option<usize>,
    paused: bool,
    mode_hint: Option<&str>,
) {
    let mut st = read_status();
    apply_remote_status_to(&mut st, queue, status, remote_track_id, cur_idx, paused, mode_hint, now_ms());
    write_status(&mut st);
}

fn get_redirect_ticket(token: &str, device_id: &str) -> Result<(String, String, String, u64), String> {
    let auth_hdr = format!("OAuth {token}");
    let proto = build_ws_protocol(device_id, None, None);
    let headers = [
        ("Authorization", auth_hdr.as_str()),
        ("Origin", YNISON_ORIGIN),
        ("Sec-WebSocket-Protocol", proto.as_str()),
    ];
    let mut ws = WssClient::connect(YNISON_REDIRECT_URL, &headers, 15)?;
    let frame = ws
        .recv_frame(15_000)?
        .ok_or("Timeout waiting for Ynison redirect response")?;
    let txt = match frame {
        WsFrame::Text(t) => t,
        WsFrame::Binary(b) => String::from_utf8_lossy(&b).into_owned(),
        WsFrame::Close(c) => return Err(format!("Redirector closed WS ({c})")),
    };
    let j = Json::parse(&txt)?;
    let host = j.get_str("host").unwrap_or("").trim().to_string();
    let ticket = j.get_str("redirect_ticket").unwrap_or("").trim().to_string();
    let session_id = j
        .get("session_id")
        .map(|v| match v {
            Json::Str(s) => s.clone(),
            Json::Num(n) => (*n as i64).to_string(),
            _ => String::new(),
        })
        .unwrap_or_default();
    let keepalive = j
        .get("keep_alive_params")
        .and_then(|k| k.get("keep_alive_time_seconds"))
        .and_then(|v| v.as_i64())
        .unwrap_or(25)
        .clamp(10, 45) as u64;
    if host.is_empty() || ticket.is_empty() {
        return Err("Ynison redirect missing host or ticket".into());
    }
    Ok((host, ticket, session_id, keepalive))
}

fn run_ynison_session(token: &str, device_id: &str, stop_flag: &'static AtomicBool) -> Result<(), String> {
    let auth_hdr = format!("OAuth {token}");
    let mut connected = None;
    let mut last_err = String::from("Ynison shard connect failed");
    for attempt in 0..3 {
        if stop_flag.load(Ordering::SeqCst) {
            return Ok(());
        }
        let (host, ticket, session_id, keepalive_sec) = get_redirect_ticket(token, device_id)?;
        let proto = build_ws_protocol(device_id, Some(&ticket), Some(&session_id));
        let headers = [
            ("Authorization", auth_hdr.as_str()),
            ("Origin", YNISON_ORIGIN),
            ("Sec-WebSocket-Protocol", proto.as_str()),
        ];
        let url = format!("wss://{host}{YNISON_STATE_PATH}");
        match WssClient::connect(&url, &headers, 8) {
            Ok(ws) => {
                connected = Some((ws, host, keepalive_sec));
                break;
            }
            Err(e) => {
                eprintln!("[ynison] Shard {host} unreachable (attempt {}): {e}", attempt + 1);
                last_err = e;
                // Fallback on last attempt: try main ynison.music.yandex.ru directly with the ticket
                if attempt == 2 {
                    let fb_url = format!("wss://ynison.music.yandex.ru{YNISON_STATE_PATH}");
                    if let Ok(ws) = WssClient::connect(&fb_url, &headers, 8) {
                        connected = Some((ws, "ynison.music.yandex.ru".to_string(), keepalive_sec));
                        break;
                    }
                }
            }
        }
    }
    let (mut ws, host, keepalive_sec) = connected.ok_or(last_err)?;
    let init_vol = (crate::bt_control::get_current_volume() as f64 / 100.0).clamp(0.0, 1.0);
    ws.send_text(&build_initial_full_state(device_id, init_vol))?;
    println!("[ynison] Connected as AtriStation (device_id={device_id}, host={host})");

    let mut is_active = false;
    let mut last_remote_session_ms: i64 = 0;
    let mut last_queue_sig = String::new();
    let mut last_server_queue: Option<Json> = None;
    let mut last_idx: i64 = -1;
    let mut last_paused: Option<bool> = None;
    let mut last_remote_vol_pct: i32 = crate::bt_control::get_current_volume();
    let mut last_ping = Instant::now();
    let mut last_status_push = Instant::now();
    let mut last_progress_push = Instant::now();
    let mut last_position_base = 0;
    let mut last_pushed_started_ts: i64 = 0;
    let mut pending_track_ack = false;
    let mut last_pushed_track = String::new();
    let mut last_pushed_paused = true;
    let mut expected_remote_track = String::new();
    let mut last_remote_sync_at: Option<Instant> = None;
    let mut last_remote_status_ts: i64 = 0;
    let mut last_remote_progress: Option<(String, i64)> = None;
    let mut last_remote_queue_ts: i64 = 0;
    let mut last_local_queue_push_at: Option<Instant> = None;
    let mut prev_local_track = String::new();
    let mut last_local_seek_at: Option<Instant> = None;
    let mut last_local_pause_at: Option<Instant> = None;
    let mut last_remote_vol_at: Option<Instant> = None;

    while !stop_flag.load(Ordering::SeqCst) {
        // Logout completely removes AtriStation from official Yandex Music app via Close(1000)
        match load_auth() {
            Some(a) if a.token == token => {}
            _ => {
                println!("[ynison] Yandex Music logged out — sending clean Close(1000) to remove AtriStation");
                send_ymusic_cmd("stop");
                ws.send_close(1000);
                return Ok(());
            }
        }

        // Standby mode when toggle is OFF: stay connected so AtriStation stays visible in YM,
        // release active playback if needed, and wake automatically if user taps AtriStation in YM!
        let enabled = is_ynison_enabled();
        if !enabled && is_active {
            println!("[ynison] Standby enabled — pausing speaker & releasing active status (staying visible in YM)");
            apply_remote_status_snapshot(None, None, None, None, true, None);
            send_ymusic_cmd("pause");
            let cur_vol = (crate::bt_control::get_current_volume() as f64 / 100.0).clamp(0.0, 1.0);
            let _ = ws.send_text(&build_initial_full_state(device_id, cur_vol));
            is_active = false;
            last_paused = Some(true);
        }

        if last_ping.elapsed() >= Duration::from_secs(keepalive_sec) {
            ws.send_ping()?;
            last_ping = Instant::now();
        }

        // Low-Latency Status & Skip Sync (ONLY when activated from official YM app;
        // never hijack active device from user's phone/headphones on local/assistant playback)
        if enabled && last_status_push.elapsed() >= Duration::from_millis(100) {
            let local_ms = read_local_playback_ms();
            if should_ignore_ynison_for_local(local_ms, last_remote_session_ms) {
                if is_active {
                    println!("[ynison] Local/assistant playback started — releasing Ynison active sync (phone/headphones unaffected)");
                    is_active = false;
                    last_pushed_track.clear();
                    last_queue_sig.clear();
                    last_remote_progress = None;
                }
                last_status_push = Instant::now();
                continue;
            }
            let st = read_status();
            let cur_vol_pct = crate::bt_control::get_current_volume();
            let remote_vol_grace = last_remote_vol_at
                .is_some_and(|t| t.elapsed() < Duration::from_millis(1200));
            if is_active && !remote_vol_grace && (cur_vol_pct - last_remote_vol_pct).abs() >= 1 {
                last_remote_vol_pct = cur_vol_pct;
                let _ = ws.send_text(&build_volume_info_msg(
                    device_id,
                    cur_vol_pct as f64 / 100.0,
                ));
            }
            let paused = st.state != "playing" && st.state != "loading";
            if let Some(sync_at) = last_remote_sync_at {
                if !expected_remote_track.is_empty() && st.track_id == expected_remote_track {
                    last_remote_sync_at = None;
                    expected_remote_track.clear();
                } else if sync_at.elapsed() < Duration::from_millis(650) {
                    last_status_push = Instant::now();
                    continue;
                } else {
                    last_remote_sync_at = None;
                    expected_remote_track.clear();
                }
            }
            let local_queue_sig = st.queue_ids.join(",");
            let position_changed = st.track_id == last_pushed_track && st.position_ms != last_position_base;
            let audio_started_changed = st.track_id == last_pushed_track
                && st.started_ts > 0
                && st.started_ts != last_pushed_started_ts;
            let track_ack_ready = pending_track_ack
                && st.track_id == last_pushed_track
                && st.duration_ms > 0
                && matches!(st.state.as_str(), "playing" | "paused");
            if position_changed {
                let pos = position_at(&st, now_ms());
                last_local_seek_at = Some(Instant::now());
                last_remote_progress = Some((st.track_id.clone(), pos));
            }
            if st.mode == "radio" {
                last_status_push = Instant::now();
                continue;
            }
            if is_active && !paused && !st.track_id.is_empty() && st.mode != "ynison" {
                let pos = position_at(&st, now_ms());
                let is_radio_mode = st.mode == "wave" || st.mode == "station";
                let server_needs_refill = is_active
                    && is_radio_mode
                    && st.track_id == last_pushed_track
                    && last_server_queue
                        .as_ref()
                        .and_then(|sq| server_queue_tracks_ahead(sq, &st.track_id))
                        .is_some_and(|(_, ahead)| ahead == 0)
                    && st.queue_ids.len().saturating_sub(st.queue_index + 1) > 3;
                let queue_changed = !is_active
                    || st.track_id != last_pushed_track
                    || (!is_radio_mode && local_queue_sig != last_queue_sig);
                if queue_changed {
                    prev_local_track = last_pushed_track.clone();
                    // If active and track is already in YM's server queue (with tracks ahead),
                    // push an index update to preserve YM's RADIO session instead of resetting it!
                    let pushed_index = if is_active {
                        last_server_queue.as_ref().and_then(|sq| {
                            let (real_idx, ahead) = server_queue_tracks_ahead(sq, &st.track_id)?;
                            if is_radio_mode && ahead <= 2 {
                                return None;
                            }
                            let _ = ws.send_text(&build_player_state_index_update(
                                device_id,
                                sq,
                                real_idx,
                                false,
                                pos,
                                st.duration_ms,
                            ));
                            Some(real_idx as i64)
                        })
                    } else {
                        None
                    };
                    if let Some(real_idx) = pushed_index {
                        last_idx = real_idx;
                    } else if is_active && is_radio_mode {
                        if let Some((msg, new_q, new_idx)) = last_server_queue
                            .as_ref()
                            .and_then(|sq| build_extended_server_queue_update(device_id, sq, &st, false, pos))
                        {
                            let _ = ws.send_text(&msg);
                            last_server_queue = Some(new_q);
                            last_idx = new_idx as i64;
                        } else {
                            let _ = ws.send_text(&build_hybrid_full_state(
                                device_id,
                                cur_vol_pct as f64 / 100.0,
                                &st,
                                true,
                            ));
                            last_idx = st.queue_index as i64;
                        }
                    } else {
                        let _ = ws.send_text(&build_hybrid_full_state(
                            device_id,
                            cur_vol_pct as f64 / 100.0,
                            &st,
                            true,
                        ));
                        last_idx = st.queue_index as i64;
                    }
                    is_active = true;
                    last_queue_sig = local_queue_sig;
                    last_paused = Some(false);
                    last_pushed_track = st.track_id.clone();
                    last_pushed_paused = false;
                    last_local_queue_push_at = Some(Instant::now());
                } else if server_needs_refill {
                    // Seamlessly append newly fetched My Wave tracks to YM's RADIO playable_list
                    // while keeping playback & progress untouched so YM can keep skipping forward!
                    if let Some((msg, new_q, new_idx)) = last_server_queue
                        .as_ref()
                        .and_then(|sq| build_extended_server_queue_update(device_id, sq, &st, false, pos))
                    {
                        println!("[ynison] Extended YM RADIO queue with refilled My Wave tracks (idx={new_idx})");
                        let _ = ws.send_text(&msg);
                        last_server_queue = Some(new_q);
                        last_queue_sig = local_queue_sig;
                        last_idx = new_idx as i64;
                        last_progress_push = Instant::now();
                    }
                } else if position_changed
                    || audio_started_changed
                    || track_ack_ready
                    || last_progress_push.elapsed() >= Duration::from_secs(2)
                {
                    last_progress_push = Instant::now();
                    pending_track_ack = false;
                    let _ = ws.send_text(&build_playing_status_msg(
                        device_id,
                        false,
                        pos,
                        st.duration_ms,
                    ));
                }
            } else if is_active {
                let track_changed = !st.track_id.is_empty() && st.track_id != last_pushed_track;
                let pause_changed = paused != last_pushed_paused;
                let pos = position_at(&st, now_ms());
                if track_changed {
                    prev_local_track = last_pushed_track.clone();
                    // Speaker skipped Next/Prev (from our app or track auto-advance):
                    // push updated current_playable_index inside update_player_state so official YM moves to the new track!
                    if let Some(ref sq) = last_server_queue {
                        if let Some(real_idx) = find_track_index_in_queue(sq, &st.track_id) {
                            let _ = ws.send_text(&build_player_state_index_update(
                                device_id,
                                sq,
                                real_idx,
                                paused,
                                pos,
                                st.duration_ms,
                            ));
                            last_idx = real_idx as i64;
                        } else {
                            let _ = ws.send_text(&build_hybrid_full_state(
                                device_id,
                                cur_vol_pct as f64 / 100.0,
                                &st,
                                true,
                            ));
                            last_idx = st.queue_index as i64;
                        }
                    } else {
                        let _ = ws.send_text(&build_hybrid_full_state(
                            device_id,
                            cur_vol_pct as f64 / 100.0,
                            &st,
                            true,
                        ));
                        last_idx = st.queue_index as i64;
                    }
                    last_pushed_track = st.track_id.clone();
                    if paused != last_pushed_paused {
                        last_local_pause_at = Some(Instant::now());
                    }
                    last_pushed_paused = paused;
                    last_paused = Some(paused);
                    last_local_queue_push_at = Some(Instant::now());
                } else if pause_changed
                    || position_changed
                    || audio_started_changed
                    || track_ack_ready
                    || (!paused && last_progress_push.elapsed() >= Duration::from_secs(2))
                {
                    last_progress_push = Instant::now();
                    pending_track_ack = false;
                    let _ = ws.send_text(&build_playing_status_msg(
                        device_id,
                        paused,
                        pos,
                        st.duration_ms,
                    ));
                    if pause_changed {
                        last_local_pause_at = Some(Instant::now());
                    }
                    last_pushed_paused = paused;
                    last_paused = Some(paused);
                }
            }
            last_position_base = st.position_ms;
            if st.started_ts > 0 {
                last_pushed_started_ts = st.started_ts;
            }
            last_status_push = Instant::now();
        }

        let Some(frame) = ws.recv_frame(25)? else {
            continue;
        };
        let txt = match frame {
            WsFrame::Text(t) => t,
            WsFrame::Binary(b) => String::from_utf8_lossy(&b).into_owned(),
            WsFrame::Close(c) => return Err(format!("Ynison WS closed ({c})")),
        };
        let Ok(msg) = Json::parse(&txt) else {
            continue;
        };

        // Handle server rebalance error codes
        if let Some(code) = msg
            .get("error")
            .and_then(|e| e.get_str("ynison_error_code"))
        {
            if code == "300100001" || code == "300100002" {
                return Err(format!("Ynison rebalance ({code})"));
            }
        }

        let active_id = msg.get_str("active_device_id_optional").unwrap_or("");
        let now_active = active_id == device_id;

        // Check volume update targeting our device
        if let Some(devs) = msg.get("devices").and_then(|v| v.as_arr()) {
            for d in devs {
                let did = d
                    .get("info")
                    .and_then(|i| i.get_str("device_id"))
                    .unwrap_or("");
                if did == device_id {
                    if let Some(v) = d
                        .get("volume_info")
                        .and_then(|vi| vi.get("volume"))
                        .and_then(|n| n.as_f64())
                    {
                        let pct = (v.clamp(0.0, 1.0) * 100.0).round() as i32;
                        if now_active && (pct - last_remote_vol_pct).abs() >= 1 {
                            last_remote_vol_pct = pct;
                            last_remote_vol_at = Some(Instant::now());
                            // Non-blocking: writes VOLUME_FILE synchronously and wakes the smooth I2C ramp thread immediately!
                            crate::bt_control::set_system_volume(pct);
                        }
                    }
                }
            }
        }

        let local_ms_in = read_local_playback_ms();
        let local_only_in = should_ignore_ynison_for_local(local_ms_in, last_remote_session_ms);
        if is_active && !now_active {
            if !local_only_in {
                println!("[ynison] Playback transferred away (active={active_id}), pausing speaker");
                apply_remote_status_snapshot(None, None, None, None, true, None);
                send_ymusic_cmd("pause");
            }
            is_active = false;
            last_paused = Some(true);
            last_remote_progress = None;
            continue;
        }
        if now_active && local_only_in {
            let ps_in = msg.get("player_state");
            let q_in = ps_in.and_then(|p| p.get("player_queue"));
            let s_in = ps_in.and_then(|p| p.get("status"));
            let q_ts_in = q_in.and_then(|q| q.get("version")).and_then(|v| v.get("timestamp_ms")).and_then(protocol_ms).unwrap_or(0);
            let s_ts_in = s_in.and_then(|s| s.get("version")).and_then(|v| v.get("timestamp_ms")).and_then(protocol_ms).unwrap_or(0);
            let q_auth_in = q_in.and_then(|q| q.get("version")).and_then(|v| v.get_str("device_id")).unwrap_or("");
            let s_auth_in = s_in.and_then(|s| s.get("version")).and_then(|v| v.get_str("device_id")).unwrap_or("");
            if is_fresh_remote_handoff(local_ms_in, q_ts_in, s_ts_in, q_auth_in, s_auth_in, device_id) {
                println!("[ynison] Official YM app took control -> resuming Ynison Connect");
                last_remote_session_ms = now_ms();
                clear_local_playback();
            } else {
                // Ignore stale active echo while local/assistant music is playing independently.
                continue;
            }
        } else if now_active && !is_active {
            last_remote_session_ms = now_ms();
            clear_local_playback();
        }
        // Wake-on-Select: if user taps AtriStation inside official Yandex Music while in Standby,
        // automatically re-enable Ynison and start playing!
        if !is_active && now_active && !is_ynison_enabled() {
            println!("[ynison] Wake-on-Select: AtriStation tapped in official YM -> auto-enabling Ynison!");
            set_ynison_enabled(true);
        }
        is_active = now_active;
        if !now_active {
            continue;
        }

        let Some(ps) = msg.get("player_state") else {
            continue;
        };
        let status = ps.get("status");
        let queue = ps.get("player_queue");
        let status_author = status
            .and_then(|s| s.get("version"))
            .and_then(|v| v.get_str("device_id"))
            .unwrap_or("");
        let queue_author = queue
            .and_then(|q| q.get("version"))
            .and_then(|v| v.get_str("device_id"))
            .unwrap_or("");
        if status_author == device_id && queue_author == device_id {
            continue; // Own echo
        }

        let paused = status
            .and_then(|s| s.get("paused"))
            .and_then(|b| b.as_bool())
            .unwrap_or(false);

        if let Some(q) = queue {
            // Always keep last_server_queue populated when playables are present (even for our own
            // echoed queue) so subsequent status-only seek frames from YM still know the active track!
            if current_queue_track(q).is_some() {
                last_server_queue = Some(q.clone());
            }
            let q_ts = q
                .get("version")
                .and_then(|v| v.get("timestamp_ms"))
                .and_then(protocol_ms)
                .unwrap_or(0);
            let stale_queue = is_stale_remote_queue(queue_author, device_id, q_ts, last_remote_queue_ts);
            if !stale_queue {
                if q_ts > last_remote_queue_ts {
                    last_remote_queue_ts = q_ts;
                }
                let cur_idx = q
                    .get("current_playable_index")
                    .and_then(protocol_ms)
                    .unwrap_or(-1);
                let mut ids: Vec<String> = Vec::new();
                if let Some(arr) = q.get("playable_list").and_then(|v| v.as_arr()) {
                    for item in arr {
                        if let Some(pid) = item.get_str("playable_id") {
                            let pid = pid.trim();
                            if !pid.is_empty() {
                                ids.push(pid.to_string());
                            }
                        }
                    }
                }
                if !ids.is_empty() && cur_idx >= 0 && (cur_idx as usize) < ids.len() {
                    let remote_track_id = &ids[cur_idx as usize];
                    // Brief monotonic guard: ignore a stale server bounce that still points to the
                    // previous track we just skipped away from locally (<600ms ago).
                    let echoing_old_local_track = last_local_queue_push_at
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(600))
                        && !prev_local_track.is_empty()
                        && remote_track_id == &prev_local_track;
                    let win_start = (cur_idx as usize).saturating_sub(5);
                    let win_end = (win_start + 40).min(ids.len());
                    let rel_idx = (cur_idx as usize) - win_start;
                    let joined = ids[win_start..win_end].join(",");
                    if !echoing_old_local_track
                        && (joined != last_queue_sig
                            || cur_idx != last_idx
                            || remote_track_id != &last_pushed_track)
                    {
                        last_queue_sig = joined.clone();
                        last_idx = cur_idx;
                        last_paused = Some(paused);
                        last_pushed_track = remote_track_id.clone();
                        last_pushed_paused = paused;
                        expected_remote_track = remote_track_id.clone();
                        last_remote_sync_at = Some(Instant::now());
                        last_remote_progress = None;
                        pending_track_ack = true;
                        let mode_tag = if paused { "pause" } else { "play" };
                        let entity_type = q.get_str("entity_type").unwrap_or("");
                        let entity_id = q.get_str("entity_id").unwrap_or("");
                        let cmd = if entity_type == "RADIO" {
                            let st_id = if entity_id.is_empty() { "user:onyourwave" } else { entity_id };
                            format!("ynison_sync_radio|{mode_tag}|{st_id}|{rel_idx}|{joined}")
                        } else {
                            format!("ynison_sync:{mode_tag}:{rel_idx}:{joined}")
                        };
                        println!("[ynison] Syncing queue ({} tracks, idx={rel_idx}, {mode_tag}, type={entity_type})", win_end - win_start);
                        let mode_hint = if entity_type == "RADIO" { "wave" } else { "ynison" };
                        apply_remote_status_snapshot(
                            queue,
                            status,
                            Some(remote_track_id),
                            Some(cur_idx as usize),
                            paused,
                            Some(mode_hint),
                        );
                        send_ymusic_cmd(&cmd);
                        continue;
                    }
                }
            }
        }

        if status_author != device_id && !status_author.is_empty() {
            let status_ts = status
                .and_then(|s| s.get("version"))
                .and_then(|v| v.get("timestamp_ms"))
                .and_then(protocol_ms)
                .unwrap_or(0);
            let local_seek_grace = last_local_seek_at
                .is_some_and(|t| t.elapsed() < Duration::from_millis(1200));
            if status_ts >= last_remote_status_ts && !local_seek_grace {
                if status_ts > last_remote_status_ts {
                    last_remote_status_ts = status_ts;
                }
                let local = read_status();
                let track_owned = queue
                    .and_then(current_queue_track)
                    .or_else(|| last_server_queue.as_ref().and_then(current_queue_track))
                    .map(|s| s.to_string())
                    .or_else(|| (!local.track_id.is_empty()).then(|| local.track_id.clone()));
                if let (Some(track), Some(progress)) =
                    (track_owned.as_deref(), status.and_then(|s| s.get("progress_ms")).and_then(protocol_ms))
                {
                    let previous = last_remote_progress.replace((track.to_string(), progress));
                    let same_track = previous.as_ref().filter(|(id, _)| id == track);
                    // A repeated progress anchor can arrive with a newer
                    // volume or pause update. It is not a new seek.
                    if !same_track.is_some_and(|(_, pos)| *pos == progress) {
                        let now = now_ms();
                        if let Some(target) = remote_seek_target(&local, track, progress, now, same_track.is_none()) {
                            println!("[ynison] Remote seek -> {target} ms (local was {} ms)", position_at(&local, now));
                            send_ymusic_cmd(&format!("seek_remote:{track}:{target}"));
                            last_status_push = Instant::now();
                        }
                    }
                }
            }
        }

        let local_pause_grace = last_local_pause_at
            .is_some_and(|t| t.elapsed() < Duration::from_millis(1200));
        if last_paused != Some(paused) {
            // Ignore stale server echo trying to undo a recent local pause/play transition.
            if local_pause_grace && status_author != device_id && paused != last_pushed_paused {
                continue;
            }
            last_paused = Some(paused);
            last_pushed_paused = paused;
            apply_remote_status_snapshot(
                queue.or(last_server_queue.as_ref()),
                status,
                None,
                None,
                paused,
                None,
            );
            send_ymusic_cmd(if paused { "pause" } else { "play" });
        }
    }
    Ok(())
}

pub fn spawn_ynison_thread(stop_flag: &'static AtomicBool) {
    // Dedicated coalescing volume worker so amixer never stalls Ynison WebSocket frames
    thread::spawn(move || {
        while !stop_flag.load(Ordering::SeqCst) {
            let pct = PENDING_REMOTE_VOL.swap(-1, Ordering::SeqCst);
            if pct >= 0 {
                crate::bt_control::set_system_volume(pct);
            } else {
                thread::sleep(Duration::from_millis(15));
            }
        }
    });
    thread::spawn(move || {
        let device_id = ynison_device_id();
        let mut backoff_sec = 2u64;
        while !stop_flag.load(Ordering::SeqCst) {
            let Some(auth) = load_auth() else {
                thread::sleep(Duration::from_secs(1));
                continue;
            };
            match run_ynison_session(&auth.token, &device_id, stop_flag) {
                Ok(()) => {
                    backoff_sec = 2;
                    thread::sleep(Duration::from_secs(2));
                }
                Err(e) => {
                    eprintln!("[ynison] Disconnected ({e}); retrying in {backoff_sec}s");
                    let mut slept = 0u64;
                    while slept < backoff_sec && !stop_flag.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_secs(1));
                        slept += 1;
                    }
                    backoff_sec = (backoff_sec * 2).min(5);
                }
            }
        }
    });
}

#[cfg(test)]
#[test]
fn remote_seek_respects_track_and_elapsed_position() {
    let now: i64 = 1_800_000_010_000;
    let mut local = YMusicStatus::default_idle();
    local.track_id = "402".into();
    local.duration_ms = 185_000;
    local.state = "loading".into();
    assert_eq!(remote_seek_target(&local, "402", 4911, now, true), None);

    local.state = "playing".into();
    local.started_ts = now - 200;
    assert_eq!(remote_seek_target(&local, "402", 4911, now, true), None);
    local.started_ts = now - 2200;
    assert_eq!(remote_seek_target(&local, "402", 4911, now, true), None);
    assert_eq!(remote_seek_target(&local, "402", 4911, now, false), Some(4911));
    local.started_ts = now - 4800;
    assert_eq!(remote_seek_target(&local, "402", 4911, now, false), None);
    assert_eq!(remote_seek_target(&local, "403", 45_000, now, false), None);
    assert_eq!(remote_seek_target(&local, "402", 45_000, now, false), Some(45_000));
    assert_eq!(remote_seek_target(&local, "402", 0, now, false), Some(0));

    assert_eq!(remote_seek_target(&local, "402", 0, now, true), Some(0));
    local.state = "loading".into();
    assert_eq!(remote_seek_target(&local, "402", 45_000, now, false), Some(45_000));
    // Remote queue timestamp is compared only against remote timestamps, never local clock!
    assert!(!is_stale_remote_queue("phone-1", "speaker-1", 1000, 0));
    assert!(!is_stale_remote_queue("phone-1", "speaker-1", 2000, 1000));
    assert!(is_stale_remote_queue("phone-1", "speaker-1", 900, 1000));
    assert!(is_stale_remote_queue("speaker-1", "speaker-1", 3000, 1000));

    let queue = Json::parse(r#"{"current_playable_index":"0","playable_list":[{"playable_id":"402"}]}"#).unwrap();
    assert_eq!(current_queue_track(&queue), Some("402"));
}

#[test]
fn remote_status_snapshot_updates_track_metadata_and_pause_state() {
    let queue = Json::parse(r#"{
        "current_playable_index": 1,
        "playable_list": [
            {"playable_id": "100", "title": "Old Track"},
            {
                "playable_id": "200",
                "title": "New Track",
                "cover_url_optional": "avatars.yandex.net/get-music-content/1/2/%%",
                "artists": [{"name": "Artist One"}],
                "albums": [{"title": "Album Two"}],
                "duration_ms": 210000
            }
        ]
    }"#).unwrap();
    let status = Json::parse(r#"{"progress_ms": 15000, "duration_ms": 210000, "paused": false}"#).unwrap();
    let mut st = YMusicStatus::default_idle();
    st.track_id = "100".into();
    st.title = "Old Track".into();
    st.position_ms = 50000;
    apply_remote_status_to(&mut st, Some(&queue), Some(&status), Some("200"), Some(1), false, Some("ynison"), 1_700_000_000_000);
    assert_eq!(st.track_id, "200");
    assert_eq!(st.title, "New Track");
    assert_eq!(st.artist, "Artist One");
    assert_eq!(st.album, "Album Two");
    assert_eq!(st.cover_url, "https://avatars.yandex.net/get-music-content/1/2/200x200");
    assert_eq!(st.state, "playing");
    assert_eq!(st.mode, "ynison");
    assert_eq!(st.position_ms, 15000);
    assert_eq!(st.duration_ms, 210000);
    assert_eq!(st.queue_index, 1);
    assert_eq!(st.started_ts, 1_700_000_000_000);

    apply_remote_status_to(&mut st, Some(&queue), None, None, None, true, None, 1_700_000_005_000);
    assert_eq!(st.state, "paused");
    assert_eq!(st.position_ms, 20000);
    assert_eq!(st.started_ts, 0);
}

#[test]
fn local_playback_never_hijacks_ynison_until_fresh_remote_handoff() {
    assert!(should_ignore_ynison_for_local(2000, 1000));
    assert!(!should_ignore_ynison_for_local(1000, 2000));
    assert!(!should_ignore_ynison_for_local(0, 0));
    // Stale server frame from before local play is ignored
    assert!(!is_fresh_remote_handoff(2000, 1900, 1950, "phone-1", "phone-1", "speaker-1"));
    // Own echo is ignored
    assert!(!is_fresh_remote_handoff(2000, 5000, 5000, "speaker-1", "speaker-1", "speaker-1"));
    // Fresh tap/play from official YM phone app cleanly resumes Ynison
    assert!(is_fresh_remote_handoff(2000, 2600, 2100, "phone-1", "phone-1", "speaker-1"));
}
