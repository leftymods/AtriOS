use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use crate::json::Json;
use crate::light::{
    is_bt_active, is_screen_overlay_active, render_clock_frame, render_error_frame,
    render_clock_with_timer_bar, render_timer_frame, screen_send_frame, screen_send_frame_raw, SCREEN_MODE_FILE,
};
use crate::status::active_error;
use crate::sys::{format_local, now_unix_i64, tzset};

const TIMERS_FILE: &str = "/var/run/atrios/timers.json";
const TIMER_DISPLAY_FILE: &str = "/var/run/atrios/timer_display.json";

pub(crate) fn get_screen_mode() -> String {
    fs::read_to_string(SCREEN_MODE_FILE)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "clock".into())
}

/// Returns (remaining_secs, total_secs) ONLY when timer_display.json requests displaying
/// an active timer (either pinned == true, or now < until). Auto-hides back to clock after timeout.
fn active_displayed_timer() -> Option<(u64, u64)> {
    let disp_raw = fs::read_to_string(TIMER_DISPLAY_FILE).ok()?;
    let dj = Json::parse(&disp_raw).ok()?;
    let timer_id = dj.get("timer_id").and_then(|v| v.as_i64()).unwrap_or(0) as u64;
    let until = dj.get("until").and_then(|v| v.as_i64()).unwrap_or(0);
    let pinned = dj.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false);
    let now = now_unix_i64();
    if !pinned && now >= until {
        return None;
    }

    let raw = fs::read_to_string(TIMERS_FILE).ok()?;
    let j = Json::parse(&raw).ok()?;
    let arr = j.as_arr()?;
    // Prefer exact timer_id; if not found (or 0), fall back to soonest active timer
    let mut exact: Option<(u64, u64)> = None;
    let mut soonest: Option<(u64, u64)> = None;
    for item in arr {
        let id = item.get("id").and_then(|v| v.as_i64()).unwrap_or(0) as u64;
        let fire_at = item.get("fire_at").and_then(|v| v.as_i64()).unwrap_or(0);
        let total = item.get("total_secs").and_then(|v| v.as_i64()).unwrap_or(1).max(1) as u64;
        if fire_at > now {
            let rem = (fire_at - now) as u64;
            if timer_id != 0 && id == timer_id {
                exact = Some((rem, total));
                break;
            }
            if soonest.map(|(b_rem, _)| rem < b_rem).unwrap_or(true) {
                soonest = Some((rem, total));
            }
        }
    }
    exact.or(soonest)
}

fn soonest_background_timer() -> Option<(u64, u64)> {
    let raw = fs::read_to_string(TIMERS_FILE).ok()?;
    let j = Json::parse(&raw).ok()?;
    let arr = j.as_arr()?;
    let now = now_unix_i64();
    let mut best: Option<(u64, u64)> = None;
    for item in arr {
        let fire_at = item.get("fire_at").and_then(|v| v.as_i64()).unwrap_or(0);
        let total = item.get("total_secs").and_then(|v| v.as_i64()).unwrap_or(1).max(1) as u64;
        if fire_at > now {
            let rem = (fire_at - now) as u64;
            if best.map(|(b, _)| rem < b).unwrap_or(true) {
                best = Some((rem, total));
            }
        }
    }
    best
}

fn effective_clock_brightness(now_hm: &str) -> u8 {
    let hour = now_hm
        .split(':')
        .next()
        .and_then(|h| h.parse::<u32>().ok())
        .unwrap_or(12);
    // OpenStation night cap: softly dimmed between 23:00 and 07:00 (~32% of 200)
    if hour >= 23 || hour < 7 { 64 } else { 200 }
}

pub fn run(_args: &[String]) -> i32 {
    let mut last_rendered = String::new();
    let mut last_bt: Option<bool> = None;
    let mut last_tz: Option<std::path::PathBuf> = None;
    let mut prev_timer: Option<(u64, u64)> = None;
    let t0 = Instant::now();

    loop {
        if let Some(err) = active_error() {
            let var = match err.code {
                1 => "wifi",
                2 | 3 => "no_internet",
                4 => "audio_err",
                5 => "update",
                7 => "kernel_panic",
                _ => err.kind.as_str(),
            };
            let buf = render_error_frame(var, t0.elapsed().as_secs_f64(), 200);
            screen_send_frame_raw(&buf);
            last_rendered.clear();
            thread::sleep(Duration::from_millis(1000 / 15));
            continue;
        }
        if is_screen_overlay_active() {
            last_rendered.clear();
            thread::sleep(Duration::from_millis(100));
            continue;
        }
        let cur_tz = fs::canonicalize("/etc/localtime").ok();
        if cur_tz != last_tz {
            unsafe { tzset() };
            last_tz = cur_tz;
        }
        let bt = is_bt_active();
        // Priority: active timer always wins over idle clock and eyes (zero flicker).
        if let Some((rem, total)) = active_displayed_timer() {
            prev_timer = Some((rem, total));
            let colon_on = (t0.elapsed().as_millis() / 500) % 2 == 0;
            let key = format!("T:{rem}:{total}:{colon_on}:{bt}");
            if key != last_rendered {
                let buf = render_timer_frame(rem, total, colon_on, bt, 200, 2, None);
                screen_send_frame(&buf);
                last_rendered = key;
                last_bt = Some(bt);
            }
            thread::sleep(Duration::from_millis(250));
            continue;
        }
        // Smooth OpenStation smoothstep slide-down + fade-out when timer auto-hides
        if let Some((rem, total)) = prev_timer.take() {
            for step in 1..=8 {
                let p = step as f64 / 8.0;
                let ease = p * p * (3.0 - 2.0 * p);
                let y_off = 2 + (12.0 * ease).round() as isize;
                let br = ((1.0 - ease) * 200.0).round().clamp(0.0, 200.0) as u8;
                let buf = render_timer_frame(rem, total, true, bt, br, y_off, None);
                screen_send_frame(&buf);
                thread::sleep(Duration::from_millis(36));
            }
            last_rendered.clear();
        }
        if get_screen_mode() != "clock" {
            last_rendered.clear();
            thread::sleep(Duration::from_millis(250));
            continue;
        }

        let now = format_local("%H:%M", None);
        let br = effective_clock_brightness(&now);
        let bg_timer = soonest_background_timer();
        let clk_key = match bg_timer {
            Some((rem, total)) => format!("C:{now}:{bt}:{br}:T{rem}/{total}"),
            None => format!("C:{now}:{bt}:{br}"),
        };
        if clk_key != last_rendered || Some(bt) != last_bt {
            let buf = match bg_timer {
                Some((rem, total)) => render_clock_with_timer_bar(&now, bt, br, rem, total),
                None => render_clock_frame(&now, bt, br),
            };
            screen_send_frame(&buf);
            last_rendered = clk_key;
            last_bt = Some(bt);
        }
        thread::sleep(Duration::from_millis(500));
    }
}
