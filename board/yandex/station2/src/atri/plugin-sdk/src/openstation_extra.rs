//! Ported OpenStation utility modules (excluding `mdns_responder` and `alarm_schedule`/`log_export`):
//! 1. `hw/render_alignment.hpp` + `hw/render_reference.hpp`
//! 2. `assistant/music_speech_gate.hpp`
//! 3. `ota/ota_trial.hpp` + `ota/ota_health.hpp`
//! 4. `assistant/volume_command.hpp`

use serde_json::{json, Value};
use std::sync::Mutex;

// ============================================================================
// #1a: hw/render_alignment.hpp
// ============================================================================

/// Keep changes in software playback latency out of the acoustic echo filter.
/// Only the reference is delayed; mic audio is never held, muted, or mixed.
pub struct RenderAlignment {
    render: Box<[f32; Self::MASK + 1]>,
    capture: Box<[f32; 512]>,
    pos: usize,
    valid: usize,
    hop: usize,
    live: usize,
    shift: usize,
    candidate: i32,
    locked: i32,
    stable: usize,
}

impl Default for RenderAlignment {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderAlignment {
    pub const HEADROOM_MS: usize = 12;

    const MASK: usize = 8191;
    const WINDOW: usize = 480; // 30 ms at 16 kHz, updated every 20 ms
    const MAX_LAG: usize = 16 * 320;
    const SEARCH_EXPIRY: usize = 16 * 2500 - Self::MAX_LAG - Self::WINDOW - 160;
    const BINS: usize = Self::WINDOW / 4;

    pub fn new() -> Self {
        const {
            assert!(Self::MAX_LAG + Self::WINDOW + 4 <= Self::MASK);
        }
        Self {
            render: vec![0.0f32; Self::MASK + 1]
                .into_boxed_slice()
                .try_into()
                .unwrap(),
            capture: vec![0.0f32; 512].into_boxed_slice().try_into().unwrap(),
            pos: 0,
            valid: 0,
            hop: 0,
            live: 0,
            shift: 0,
            candidate: -1,
            locked: -1,
            stable: 0,
        }
    }

    pub fn reset(&mut self) {
        self.pos = 0;
        self.shift = 0;
        self.valid = 0;
        self.hop = 0;
        self.live = 0;
        self.candidate = -1;
        self.locked = -1;
        self.stable = 0;
    }

    pub fn delay_ms(&self) -> usize {
        if self.locked >= 0 {
            ((self.locked as usize) + 8) / 16
        } else {
            0
        }
    }

    pub fn settled(&self) -> bool {
        self.locked >= 0 && self.stable >= 10 && self.live > Self::SEARCH_EXPIRY
    }

    pub fn shift_ms(&self) -> usize {
        (self.shift + 8) / 16
    }

    pub fn process(&mut self, mic: &[f32], reference: &mut [f32]) {
        let count = mic.len().min(reference.len());
        for i in 0..count {
            if reference[i].abs() > 4.0 {
                self.live = 16 * 2500;
            }
            if self.live == 0 {
                if self.valid > 0 {
                    self.reset();
                }
                continue;
            }
            self.live -= 1;
            let p = self.pos & Self::MASK;
            self.render[p] = reference[i];
            self.capture[self.pos & 511] = mic[i];
            reference[i] = if self.valid >= self.shift {
                self.render[self.pos.wrapping_sub(self.shift) & Self::MASK]
            } else {
                0.0
            };
            self.pos = (self.pos + 1) & Self::MASK;
            self.valid = (self.valid + 1).min(Self::MASK);
            self.hop += 1;
            if self.hop == 320 {
                self.hop = 0;
                if self.live > Self::SEARCH_EXPIRY && self.valid >= Self::WINDOW + 4 {
                    if self.stable < 10 {
                        self.stable += 1;
                    }
                    self.estimate();
                } else {
                    self.candidate = -1;
                    self.stable = 0;
                }
            }
        }
    }

    fn fine_score(&self, lag: usize) -> f32 {
        let mut dot = 0.0f32;
        let mut xx = 0.0f32;
        let mut yy = 0.0f32;
        let start = (self.pos as isize) - (Self::WINDOW as isize);
        let end = self.pos as isize;
        for i in start..end {
            let x = self.capture[(i as usize) & 511]
                - 0.9 * self.capture[((i - 1) as usize) & 511];
            let ri = i - (lag as isize);
            let y = self.render[(ri as usize) & Self::MASK]
                - 0.9 * self.render[((ri - 1) as usize) & Self::MASK];
            dot += x * y;
            xx += x * x;
            yy += y * y;
        }
        if xx < (9 * Self::WINDOW) as f32 || yy < (100 * Self::WINDOW) as f32 {
            return 0.0;
        }
        dot.abs() / (xx * yy).sqrt()
    }

    fn estimate(&mut self) {
        if self.locked >= 0 && self.fine_score(self.locked as usize) > 0.38 {
            self.candidate = -1;
            return;
        }
        let distance = (self.valid - Self::WINDOW - 4).min(Self::MAX_LAG) / 4;
        let mut x = [0.0f32; Self::BINS];
        let mut y = vec![0.0f32; Self::BINS + Self::MAX_LAG / 4];

        let decimate = |data: &[f32], index: isize, wrap: usize| -> f32 {
            let mut result = 0.0f32;
            for j in 0..4isize {
                let idx = (index + j) as usize & wrap;
                let prev = (index + j - 4) as usize & wrap;
                result += data[idx] - 0.9 * data[prev];
            }
            result * 0.25
        };

        let mut xx = 0.0f32;
        for (i, slot) in x.iter_mut().enumerate() {
            let idx = (self.pos as isize) - (Self::WINDOW as isize) + (4 * i) as isize;
            let v = decimate(&*self.capture, idx, 511);
            *slot = v;
            xx += v * v;
        }
        if xx < (Self::BINS * 9) as f32 {
            self.candidate = -1;
            return;
        }
        for (i, slot) in y.iter_mut().take(Self::BINS + distance).enumerate() {
            let idx = (self.pos as isize)
                - (Self::WINDOW as isize)
                + 4 * (i as isize - distance as isize);
            *slot = decimate(&*self.render, idx, Self::MASK);
        }

        let mut best = 0.0f32;
        let mut other = 0.0f32;
        let mut lag: i32 = -1;
        let mut yy = 0.0f64;
        for j in 0..Self::BINS {
            let v = y[distance + j] as f64;
            yy += v * v;
        }
        for d in 0..=distance {
            let base = distance - d;
            if d > 0 {
                let v0 = y[base] as f64;
                let vb = y[base + Self::BINS] as f64;
                yy += v0 * v0 - vb * vb;
            }
            if yy < (Self::BINS * 100) as f64 {
                continue;
            }
            let mut xy = 0.0f32;
            for j in 0..Self::BINS {
                xy += x[j] * y[base + j];
            }
            let score = (xy * xy) / (xx * yy as f32);
            let cur_lag = (4 * d) as i32;
            if score > best {
                if cur_lag - lag > 32 {
                    other = best;
                }
                best = score;
                lag = cur_lag;
            } else if cur_lag - lag > 32 {
                other = other.max(score);
            }
        }
        if best < 0.25 || other > best * 0.94 || lag < 0 {
            self.candidate = -1;
            return;
        }
        let mut peak = 0.0f32;
        let mut chosen = lag as usize;
        let lo = (lag - 4).max(0) as usize;
        let hi = (lag + 4).min((4 * distance) as i32) as usize;
        for d in lo..=hi {
            let s = self.fine_score(d);
            if s > peak {
                peak = s;
                chosen = d;
            }
        }
        if peak < 0.44 || (self.locked >= 0 && (chosen as i32 - self.locked).abs() < 32) {
            self.candidate = -1;
            return;
        }
        if self.candidate >= 0 && (chosen as i32 - self.candidate).abs() <= 4 {
            self.locked = chosen as i32;
            self.stable = 0;
            self.shift = chosen.saturating_sub(16 * Self::HEADROOM_MS);
            self.candidate = -1;
        } else {
            self.candidate = chosen as i32;
        }
    }
}

// ============================================================================
// #1b: hw/render_reference.hpp
// ============================================================================

/// 48 -> 16 kHz symmetric Blackman-windowed sinc decimator (fc 6.95 kHz).
pub struct SpeechDecimator {
    history: [f32; 2 * Self::TAPS],
    pos: usize,
    phase: u32,
}

impl Default for SpeechDecimator {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeechDecimator {
    const TAPS: usize = 41;
    const WEIGHTS: [f32; 21] = [
        -0.0000196694, -0.0001392419, -0.0002123045, 0.0001621069, 0.0010803662,
         0.0016926004,  0.0005004839, -0.0029483805, -0.0062574496, -0.0048311693,
         0.0038697140,  0.0153418170,  0.0181514884,  0.0024342280, -0.0278093060,
        -0.0497717275, -0.0327397745,  0.0391292332,  0.1486666626,  0.2489284064,
         0.2895438324,
    ];

    pub fn new() -> Self {
        Self {
            history: [0.0; 2 * Self::TAPS],
            pos: 0,
            phase: 0,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn push(&mut self, x: f32) -> Option<f32> {
        self.history[self.pos] = x;
        self.history[self.pos + Self::TAPS] = x;
        self.pos += 1;
        if self.pos == Self::TAPS {
            self.pos = 0;
        }
        self.phase += 1;
        if self.phase < 3 {
            return None;
        }
        self.phase = 0;
        let p = &self.history[self.pos..self.pos + Self::TAPS];
        let mut y = Self::WEIGHTS[20] * p[20];
        for j in 0..20 {
            y += Self::WEIGHTS[j] * (p[j] + p[40 - j]);
        }
        Some(y)
    }
}

struct RenderRefQueue {
    fifo: Vec<f32>,
    head: usize,
    queued: usize,
    epoch: u64,
    last_write_ms: i64,
}

impl RenderRefQueue {
    fn clear(&mut self) {
        self.head = 0;
        self.queued = 0;
    }
}

/// One writer (playback thread), one reader (mic clock) render reference ring.
pub struct RenderReference {
    decimator: Mutex<SpeechDecimator>,
    queue: Mutex<RenderRefQueue>,
}

impl Default for RenderReference {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderReference {
    const MAX_AGE_MS: i64 = 240;
    const SIZE: usize = 16 * (Self::MAX_AGE_MS as usize);

    pub fn new() -> Self {
        Self {
            decimator: Mutex::new(SpeechDecimator::new()),
            queue: Mutex::new(RenderRefQueue {
                fifo: vec![0.0; Self::SIZE],
                head: 0,
                queued: 0,
                epoch: 0,
                last_write_ms: 0,
            }),
        }
    }

    pub fn begin(&self, epoch: u64) {
        if let Ok(mut dec) = self.decimator.lock() {
            dec.reset();
        }
        if let Ok(mut q) = self.queue.lock() {
            q.epoch = epoch;
            q.clear();
        }
    }

    /// Stereo s16 at 48 kHz. `None` represents actual written silence.
    pub fn write(&self, stereo: Option<&[i16]>, frames: usize, now_ms: i64) {
        let mut remaining = frames;
        let mut offset = 0usize;
        let mut block = [0.0f32; 512];
        while remaining > 0 {
            let take = remaining.min(block.len() * 3);
            let mut n = 0usize;
            {
                let mut dec = self.decimator.lock().unwrap_or_else(|e| e.into_inner());
                for i in 0..take {
                    let sample = match stereo {
                        Some(buf) => {
                            let l = buf[offset + 2 * i] as f32;
                            let r = buf[offset + 2 * i + 1] as f32;
                            0.5 * (l + r)
                        }
                        None => 0.0,
                    };
                    if let Some(y) = dec.push(sample) {
                        block[n] = y;
                        n += 1;
                    }
                }
            }
            if stereo.is_some() {
                offset += take * 2;
            }
            remaining -= take;
            if n == 0 {
                continue;
            }
            let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            if now_ms - q.last_write_ms > Self::MAX_AGE_MS {
                q.clear();
            }
            q.last_write_ms = now_ms;
            let tail = (q.head + q.queued) % Self::SIZE;
            let first = n.min(Self::SIZE - tail);
            q.fifo[tail..tail + first].copy_from_slice(&block[..first]);
            if n > first {
                let rem = n - first;
                q.fifo[..rem].copy_from_slice(&block[first..n]);
            }
            q.queued += n;
            if q.queued > Self::SIZE {
                q.head = (q.head + q.queued - Self::SIZE) % Self::SIZE;
                q.queued = Self::SIZE;
            }
        }
    }

    pub fn read(&self, dst: &mut [f32], epoch: u64, now_ms: i64) -> usize {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.epoch != epoch || now_ms - q.last_write_ms > Self::MAX_AGE_MS {
            q.clear();
        }
        let n = dst.len().min(q.queued);
        let first = n.min(Self::SIZE - q.head);
        dst[..first].copy_from_slice(&q.fifo[q.head..q.head + first]);
        if n > first {
            let rem = n - first;
            dst[first..n].copy_from_slice(&q.fifo[..rem]);
        }
        dst[n..].fill(0.0);
        q.head = (q.head + n) % Self::SIZE;
        q.queued -= n;
        n
    }

    pub fn discard(&self) {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        q.clear();
    }
}

// ============================================================================
// #2: assistant/music_speech_gate.hpp
// ============================================================================

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveEvent {
    pub audio: Vec<u8>,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolCall {
    pub name: String,
}

pub fn music_mutation_tool(name: &str, args: &Value) -> bool {
    if name == "music_control" {
        return args
            .get("action")
            .and_then(Value::as_str)
            .map(|a| a != "status")
            .unwrap_or(false);
    }
    const TOOLS: &[&str] = &[
        "play_default",
        "play_liked",
        "play_uri",
        "enqueue",
        "resume",
        "pause",
        "stop",
        "next",
        "previous",
        "like",
        "unlike",
        "dislike",
        "undislike",
        "clear_rating",
        "seek",
        "repeat",
        "shuffle",
        "queue_edit",
        "playlist_create",
        "playlist_add",
        "playlist_remove",
        "save_queue",
    ];
    if let Some(rest) = name.strip_prefix("plugin_ma_") {
        if TOOLS.contains(&rest) {
            return true;
        }
    }
    name == "plugin_ma_sleep_timer"
        && args
            .get("operation")
            .and_then(Value::as_str)
            .map(|op| op != "get")
            .unwrap_or(false)
}

pub fn ma_reply_policy(name: &str, args: &Value, mut result: Value) -> Value {
    if !name.starts_with("plugin_ma_") || !music_mutation_tool(name, args) {
        return result;
    }
    let data = match result.get("json").and_then(Value::as_object) {
        Some(obj) => obj.clone(),
        None => return result,
    };
    let truth = |v: &Value, k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
    let data_truth = |k: &str| data.get(k).and_then(Value::as_bool).unwrap_or(false);
    let data_str = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or("");

    let status = data_str("status");
    let failed = !truth(&result, "ok")
        || !data_truth("ok")
        || !data_str("error").is_empty()
        || status == "failed"
        || status == "error"
        || status == "cancelled";

    let synchronous = name == "plugin_ma_unlike"
        || name == "plugin_ma_like"
        || name == "plugin_ma_repeat"
        || name == "plugin_ma_shuffle"
        || name == "plugin_ma_enqueue"
        || (name == "plugin_ma_queue_edit"
            && args.get("operation").and_then(Value::as_str).unwrap_or("") != "play")
        || name == "plugin_ma_sleep_timer";

    let confirmed = data_truth("confirmed")
        || status == "success"
        || (name == "plugin_ma_playlist_create" && data.get("created").is_some())
        || (synchronous
            && data_truth("accepted")
            && data.get("confirmed").is_none()
            && data_str("verify_with").is_empty()
            && status.is_empty());

    let acknowledge_dislike = name == "plugin_ma_dislike"
        && !failed
        && confirmed
        && data_str("confirmationText") == "Дизлайк поставлен";

    if let Some(obj) = result.as_object_mut() {
        obj.insert("silent".to_string(), Value::Bool(!failed && confirmed && !acknowledge_dislike));
        if acknowledge_dislike {
            obj.insert(
                "confirmationText".to_string(),
                Value::String("Дизлайк поставлен".to_string()),
            );
        }
        obj.insert("stopSession".to_string(), Value::Bool(true));
        if failed {
            obj.insert("ok".to_string(), Value::Bool(false));
            let err = if data_truth("rating_confirmed") {
                "Дизлайк сохранён, но переключение на следующий трек не подтверждено."
            } else {
                "Не удалось выполнить команду Music Assistant"
            };
            obj.insert("error".to_string(), Value::String(err.to_string()));
        } else if !confirmed {
            obj.insert(
                "replyInstruction".to_string(),
                Value::String(
                    "Скажи только: «Выполнение пока не подтверждено». Не повторяй команду."
                        .to_string(),
                ),
            );
        }
    }
    result
}

/// Keep audio and displayed text behind the same gate until intent/tool is known.
pub struct MusicSpeechGate {
    resolved: bool,
    hold: bool,
    tool_seen: bool,
    held: Vec<LiveEvent>,
    bytes: usize,
}

impl Default for MusicSpeechGate {
    fn default() -> Self {
        Self::new()
    }
}

impl MusicSpeechGate {
    pub const MAX_BYTES: usize = 8 * 1024 * 1024;

    pub fn new() -> Self {
        Self {
            resolved: false,
            hold: true,
            tool_seen: false,
            held: Vec::new(),
            bytes: 0,
        }
    }

    pub fn reset(&mut self) {
        self.resolved = false;
        self.hold = true;
        self.tool_seen = false;
        self.discard();
    }

    pub fn discard(&mut self) {
        self.held.clear();
        self.bytes = 0;
    }

    pub fn allow_reply(&mut self) {
        self.discard();
        self.resolved = true;
        self.hold = false;
        self.tool_seen = true;
    }

    pub fn transcript(&mut self, text: &str) {
        if self.tool_seen {
            return;
        }
        let s = text.to_lowercase();
        const COMMAND_STEMS: &[&str] = &[
            "включ", "выключ", "переключ", "постав", "добав", "убери", "удал", "созда", "сохран",
            "перемота", "останов", "продолж", "лайк", "повтори",
        ];
        const MEDIA_STEMS: &[&str] = &[
            "музык", "трек", "песн", "плейлист", "очеред", "дальше", "назад", "пауз", "следующ",
            "предыдущ",
        ];
        let command = COMMAND_STEMS.iter().any(|c| s.contains(c))
            || MEDIA_STEMS.iter().any(|m| s.contains(m));
        self.resolved = true;
        self.hold = command;
    }

    pub fn holding(&self) -> bool {
        !self.resolved || self.hold
    }

    pub fn stash(&mut self, ev: LiveEvent) -> bool {
        let n = ev.audio.len() + ev.text.len();
        if self.bytes + n > Self::MAX_BYTES {
            return false; // fail closed
        }
        self.bytes += n;
        self.held.push(ev);
        true
    }

    pub fn release(&mut self) -> Vec<LiveEvent> {
        self.bytes = 0;
        std::mem::take(&mut self.held)
    }

    pub fn tools(&mut self, calls: &[ToolCall]) {
        self.tool_seen = true;
        let musical = calls
            .iter()
            .any(|c| c.name == "music_control" || c.name.starts_with("plugin_ma_"));
        if musical {
            self.discard();
            self.hold = true;
            self.resolved = true;
        } else {
            if self.holding() {
                self.discard();
            }
            self.resolved = true;
        }
    }
}

// ============================================================================
// #4a: ota/ota_trial.hpp
// ============================================================================

pub const OTA_TRIAL_PATH: &str = "/data/local/openstation/ota_trial";

pub const OTA_TRIAL_PREPARE: &str = r#"
D=/data/local/openstation
prepare_previous() {
  chmod 755 "$D/ota_tmp/openstationd" || return 1
  BOOT=$(cat /proc/sys/kernel/random/boot_id) || return 1
  [ -n "$BOOT" ] && [ -x "$D/openstationd" ] && [ -s "$D/openstationd" ] || return 1
  cp -f "$D/openstationd" "$D/openstationd.prev.tmp" &&
    chmod 755 "$D/openstationd.prev.tmp" &&
    mv -f "$D/openstationd.prev.tmp" "$D/openstationd.prev" || return 1
  rm -f "$D/firmware_manifest.json.prev" "$D/ota_committed" || return 1
  if [ -s "$D/firmware_manifest.json" ]; then
    cp -f "$D/firmware_manifest.json" "$D/firmware_manifest.json.prev" || return 1
  fi
  printf '%s %s\n' "$BOOT" "$TARGET_VER" > "$D/ota_trial.tmp" || return 1
  HAS_PREV=1
}
if ! prepare_previous; then
  echo 'Не удалось сохранить предыдущую версию перед OTA' > "$D/ota_last_error.txt"
  mv -f "$D/ota_apply.sh" "$D/ota_apply.failed.sh"
  rm -f "$D/pause_usb_guard" 2>/dev/null || true
  exit 1
fi
"#;

pub const OTA_TRIAL_GUARD: &str = r#"
D=/data/local/openstation
read old target < "$D/ota_trial" || exit 0
boot=$(cat /proc/sys/kernel/random/boot_id) || exit 0
[ -n "$boot" ] && [ "$boot" != "$old" ] && [ -n "$target" ] || exit 0
[ -s "$D/openstationd.prev" ] && [ -x "$D/openstationd.prev" ] || exit 0
if [ "$target" != "$1" ]; then
  cmp -s "$D/openstationd.prev" "$D/openstationd" || exit 0
fi
lock="$D/ota_guard.$boot"
mkdir "$lock" 2>/dev/null || exit 0
trap 'rmdir "$lock" 2>/dev/null || true' EXIT
if [ -e "$D/ota_apply.sh" ]; then
  mv -f "$D/ota_apply.sh" "$D/ota_apply.failed.sh" || exit 1
fi
same_trial() {
  [ "$(cat "$D/ota_trial" 2>/dev/null)" = "$old $target" ] &&
    [ ! -e "$D/ota_apply.sh" ] && [ -z "$(getprop sys.powerctl)" ]
}
restore_manifest() {
  if [ -s "$D/firmware_manifest.json.prev" ]; then
    mv -f "$D/firmware_manifest.json.prev" "$D/firmware_manifest.json"
  else
    rm -f "$D/firmware_manifest.json"
  fi
}
if [ "$target" != "$1" ]; then
  same_trial || exit 0
  restore_manifest || exit 1
  echo 'После прерванного обновления загружена предыдущая версия.' > "$D/ota_last_error.txt"
  rm -f "$D/ota_committed" "$D/ota_pulse" "$D/post_ota_wizard.ver" "$D/ota_trial"
  exit 0
fi
committed=
if [ -f "$D/ota_committed" ]; then read -r committed < "$D/ota_committed"; fi
n=0
seen=0
stable=0
last=
lastpid=
while [ "$n" -lt 96 ]; do
  sleep 5
  n=$((n+1))
  same_trial || exit 0
  [ "$(getprop sys.boot_completed)" = 1 ] || continue
  seen=$((seen+1))
  pid=; version=; source_boot=; source_pid=; tick=
  read pid version < "$D/openstationd.ready" 2>/dev/null || true
  read source_boot source_pid tick < "$D/ota_pulse" 2>/dev/null || true
  if [ "$committed" = "$old $target" ] && [ "$version" = "$target" ] && [ "$boot" = "$source_boot" ] &&
     [ -n "$pid" ] && [ "$source_pid" = "$pid" ] && [ -n "$tick" ] &&
     [ "$(readlink "/proc/$pid/exe")" = "$D/openstationd" ]; then
    if [ "$lastpid" != "$pid" ]; then stable=0; last=; fi
    if [ "$tick" != "$last" ]; then stable=$((stable+1)); fi
    lastpid=$pid
    last=$tick
    if [ "$stable" -ge 7 ]; then
      same_trial || exit 0
      rm -f "$D/ota_trial" || exit 1
      rm -f "$D/openstationd.prev" "$D/firmware_manifest.json.prev" "$D/ota_pulse" "$D/ota_committed"
      exit 0
    fi
  else
    stable=0
  fi
  [ "$seen" -lt 36 ] || break
done
[ "$seen" -ge 36 ] && same_trial || exit 0
export LD_LIBRARY_PATH=$D/lib:/vendor/lib64:/system/lib64
case "$(timeout 5 "$D/openstationd.prev" --version 2>/dev/null)" in
  "openstationd "*) ;;
  *) exit 1 ;;
esac
same_trial || exit 0
mv -f "$D/openstationd.prev" "$D/openstationd" || exit 1
restore_manifest || echo 'Не удалось восстановить манифест' >> "$D/boot.log"
echo 'Обновление не завершилось или служба не ответила после загрузки Android. Выполнен откат демона.' > "$D/ota_last_error.txt"
rm -f "$D/ota_committed" "$D/ota_pulse" "$D/openstationd.ready" "$D/post_ota_wizard.ver" "$D/ota_trial"
sync
for sig in TERM KILL; do
  for p in $(pidof openstationd 2>/dev/null); do
    if [ "$(readlink "/proc/$p/exe")" = "$D/openstationd (deleted)" ]; then kill -"$sig" "$p"; fi
  done
  sleep 2
done
if ! pidof openstationd >/dev/null 2>&1; then
  "$D/openstationd" --daemon </dev/null >>"$D/boot.log" 2>&1
fi
"#;

// ============================================================================
// #4b: ota/ota_health.hpp
// ============================================================================

pub fn trim_ota_ws(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
}

pub fn normalize_firmware_version(raw: &str) -> String {
    let s = trim_ota_ws(raw);
    let stripped = s
        .strip_prefix('v')
        .or_else(|| s.strip_prefix('V'))
        .unwrap_or(s);
    trim_ota_ws(stripped).to_string()
}

pub fn format_daemon_ready_marker(pid: i64, fw_version: &str) -> String {
    let ver = normalize_firmware_version(fw_version);
    if ver.is_empty() {
        format!("{pid}\n")
    } else {
        format!("{pid} {ver}\n")
    }
}

pub fn parse_daemon_ready_marker(raw: &str) -> Option<(i64, String)> {
    let s = trim_ota_ws(raw);
    if s.is_empty() {
        return None;
    }
    let mut parts = s.split(|c| c == ' ' || c == '\t');
    let pid_str = parts.next()?;
    if pid_str.is_empty() || !pid_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pid: i64 = pid_str.parse().ok()?;
    if pid <= 0 {
        return None;
    }
    let rest = s[pid_str.len()..].trim_matches(|c| matches!(c, ' ' | '\t'));
    let ver = if rest.is_empty() {
        String::new()
    } else {
        let token = rest
            .split(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
            .next()
            .unwrap_or("");
        normalize_firmware_version(token)
    };
    Some((pid, ver))
}

pub fn ready_marker_matches_version(raw: &str, expected_ver: &str) -> bool {
    let Some((_pid, ver)) = parse_daemon_ready_marker(raw) else {
        return false;
    };
    let exp = normalize_firmware_version(expected_ver);
    !exp.is_empty() && !ver.is_empty() && ver == exp
}

pub fn should_show_post_ota_wizard(post_ota_ver: &str, running_fw_ver: &str) -> bool {
    let post_norm = normalize_firmware_version(post_ota_ver);
    let fw_norm = normalize_firmware_version(running_fw_ver);
    !post_norm.is_empty() && !fw_norm.is_empty() && post_norm == fw_norm
}

pub fn parse_last_ota_error(raw: &str, max_bytes: usize) -> String {
    let s = trim_ota_ws(raw);
    if s.is_empty() {
        return String::new();
    }
    if max_bytes > 0 && s.len() > max_bytes {
        let mut cut = max_bytes;
        while cut > 0 && !s.is_char_boundary(cut) {
            cut -= 1;
        }
        let truncated = trim_ota_ws(&s[..cut]);
        if truncated.is_empty() {
            return String::new();
        }
        return format!("{truncated}...");
    }
    s.to_string()
}

pub fn needs_boot_apk_repair(
    package_known: bool,
    installed: bool,
    actual_sha: &str,
    expected_sha: &str,
) -> bool {
    package_known
        && !expected_sha.is_empty()
        && (!installed || (!actual_sha.is_empty() && actual_sha != expected_sha))
}

pub fn should_flag_ota_apk_component(
    live_mismatch_or_missing: bool,
    tracked_sha: &str,
    remote_sha: &str,
    semver_cmp: i32,
) -> bool {
    if remote_sha.is_empty() {
        return false;
    }
    if live_mismatch_or_missing {
        return true;
    }
    if tracked_sha.is_empty() {
        return semver_cmp > 0;
    }
    tracked_sha != remote_sha
}

// ============================================================================
// #6: assistant/volume_command.hpp
// ============================================================================

pub const VOICE_VOLUME_STEP: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeOperation {
    None,
    Absolute,
    Relative,
    Clarify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeCommand {
    pub operation: VolumeOperation,
    pub amount: i32,
}

impl Default for VolumeCommand {
    fn default() -> Self {
        Self {
            operation: VolumeOperation::None,
            amount: 0,
        }
    }
}

pub fn valid_volume_request(args: &Value, local: bool) -> bool {
    let pct = args.get("percent");
    let delta = args.get("deltaPercent");
    let direction = args.get("direction");
    let steps = args.get("steps");
    let target = args.get("target");

    let is_int_in = |v: Option<&Value>, lo: f64, hi: f64| -> bool {
        let Some(val) = v else { return false };
        let Some(n) = val.as_f64() else { return false };
        n >= lo && n <= hi && n == n.trunc()
    };

    if local {
        if target.is_some() || steps.is_some() || direction.is_some() || (pct.is_some() && delta.is_some()) {
            return false;
        }
        return if pct.is_some() {
            is_int_in(pct, 0.0, 100.0)
        } else {
            is_int_in(delta, -100.0, 100.0)
        };
    }

    if delta.is_some() || (pct.is_some() && direction.is_some()) {
        return false;
    }
    let stage = target.and_then(Value::as_str).unwrap_or("all");
    if pct.is_some() {
        return steps.is_none()
            && is_int_in(pct, 0.0, 100.0)
            && matches!(stage, "all" | "woofer" | "tweeters" | "headphones");
    }
    let Some(dir_val) = direction else {
        return false;
    };
    if stage != "all" {
        return false;
    }
    match dir_val.as_str().unwrap_or("") {
        "mute" => steps.is_none(),
        "up" | "down" => steps.is_none() || is_int_in(steps, 1.0, 10.0),
        _ => false,
    }
}

fn normalize_spoken_words(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars().flat_map(|c| c.to_lowercase()) {
        let ch = if ch == 'ё' { 'е' } else { ch };
        if ch.is_alphanumeric() {
            out.push(ch);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

/// Preserve complete numeric tokens and unsupported signs/fractions so they
/// cannot be silently turned into a different integer.
pub fn normalize_volume_phrase(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::new();
    let mut words = String::new();

    let add = |out: &mut String, s: &str| {
        if !s.is_empty() {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(s);
        }
    };
    let flush = |out: &mut String, words: &mut String| {
        let norm = normalize_spoken_words(words);
        add(out, &norm);
        words.clear();
    };

    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        let is_digit = b.is_ascii_digit();
        let signed_digit = (b == b'-' || b == b'+')
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit();

        if is_digit || signed_digit {
            flush(&mut out, &mut words);
            let start = i;
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_digit()
                    || ((bytes[i] == b'.' || bytes[i] == b',')
                        && i + 1 < bytes.len()
                        && bytes[i + 1].is_ascii_digit()))
            {
                i += 1;
            }
            add(&mut out, &raw[start..i]);
        } else if b == b'-' || raw[i..].starts_with('−') || raw[i..].starts_with('–') {
            words.push_str(" минус ");
            i += if b == b'-' { 1 } else { 3 };
        } else if b == b'+' {
            words.push_str(" плюс ");
            i += 1;
        } else if b == b'/'
            || ((b == b'.' || b == b',')
                && i + 1 < bytes.len()
                && bytes[i + 1].is_ascii_digit()
                && (i == 0 || b == b'.' || bytes[i - 1].is_ascii_whitespace()))
        {
            words.push_str(" дробь ");
            i += 1;
        } else if raw[i..].starts_with('½') || raw[i..].starts_with('¼') || raw[i..].starts_with('¾')
        {
            words.push_str(" дробь ");
            i += 2;
        } else if b == b'%' {
            words.push_str(" процентов ");
            i += 1;
        } else {
            let ch = raw[i..].chars().next().unwrap();
            words.push(ch);
            i += ch.len_utf8();
        }
    }
    flush(&mut out, &mut words);
    out
}

fn recovery_wake_prefix<'a>(normalized_text: &'a str, names: &str) -> Option<&'a str> {
    let mut best: Option<&'a str> = None;
    for raw_entry in names.split(['/', ';', ',']) {
        let entry = raw_entry
            .split([':', '#', '@'])
            .next()
            .unwrap_or("")
            .replace('▁', " ");
        let norm = normalize_spoken_words(&entry);
        if norm.is_empty() {
            continue;
        }
        let matches = normalized_text == norm
            || normalized_text
                .strip_prefix(&norm)
                .map(|rest| rest.starts_with(' '))
                .unwrap_or(false);
        if matches && best.map(|b| norm.len() > b.len()).unwrap_or(true) {
            best = Some(&normalized_text[..norm.len()]);
        }
    }
    best
}

pub fn volume_number_word(word: &str) -> Option<i32> {
    match word {
        "ноль" | "нуль" | "нуля" => Some(0),
        "один" | "одна" | "одну" | "одного" | "одной" => Some(1),
        "два" | "две" | "двух" => Some(2),
        "три" | "трех" => Some(3),
        "четыре" | "четырех" => Some(4),
        "пять" | "пяти" => Some(5),
        "шесть" | "шести" => Some(6),
        "семь" | "семи" => Some(7),
        "восемь" | "восьми" => Some(8),
        "девять" | "девяти" => Some(9),
        "десять" | "десяти" => Some(10),
        "одиннадцать" | "одиннадцати" => Some(11),
        "двенадцать" | "двенадцати" => Some(12),
        "тринадцать" | "тринадцати" => Some(13),
        "четырнадцать" | "четырнадцати" => Some(14),
        "пятнадцать" | "пятнадцати" => Some(15),
        "шестнадцать" | "шестнадцати" => Some(16),
        "семнадцать" | "семнадцати" => Some(17),
        "восемнадцать" | "восемнадцати" => Some(18),
        "девятнадцать" | "девятнадцати" => Some(19),
        "двадцать" | "двадцати" => Some(20),
        "тридцать" | "тридцати" => Some(30),
        "сорок" | "сорока" => Some(40),
        "пятьдесят" | "пятидесяти" => Some(50),
        "шестьдесят" | "шестидесяти" => Some(60),
        "семьдесят" | "семидесяти" => Some(70),
        "восемьдесят" | "восьмидесяти" => Some(80),
        "девяносто" | "девяноста" => Some(90),
        "сто" | "ста" => Some(100),
        "двести" => Some(200),
        "триста" => Some(300),
        "четыреста" => Some(400),
        "пятьсот" => Some(500),
        "шестьсот" => Some(600),
        "семьсот" => Some(700),
        "восемьсот" => Some(800),
        "девятьсот" => Some(900),
        _ => None,
    }
}

pub fn parse_volume_number(words: &[&str]) -> Option<i32> {
    if words.is_empty() || words.len() > 2 || words[0].is_empty() {
        return None;
    }
    let first = words[0];
    if first.as_bytes()[0].is_ascii_digit() {
        if words.len() != 1 {
            return None;
        }
        let mut value = 0i32;
        for b in first.bytes() {
            if !b.is_ascii_digit() {
                return None;
            }
            value = value * 10 + (b - b'0') as i32;
            if value > 100 {
                return None;
            }
        }
        return Some(value);
    }
    let mut value = volume_number_word(first)?;
    if !(0..=100).contains(&value) {
        return None;
    }
    if words.len() == 2 {
        let unit = volume_number_word(words[1])?;
        if value < 20 || value >= 100 || value % 10 != 0 || !(1..=9).contains(&unit) {
            return None;
        }
        value += unit;
    }
    Some(value)
}

pub fn parse_volume_command(raw: &str, names: &str) -> VolumeCommand {
    if raw.contains('"') || raw.contains('«') || raw.contains('“') {
        return VolumeCommand::default();
    }
    let mut text = normalize_volume_phrase(raw);
    if let Some(prefix) = recovery_wake_prefix(&text, names) {
        let prefix_len = prefix.len();
        text = if text.len() == prefix_len {
            String::new()
        } else {
            text[prefix_len + 1..].to_string()
        };
    }
    let mut w: Vec<&str> = text.split_whitespace().collect();
    if w.is_empty() {
        return VolumeCommand::default();
    }

    const BLOCK_WORDS: &[&str] = &[
        "не", "потом", "затем", "и", "скажи", "расскажи", "голоса", "голос", "бас", "баса",
        "сабвуфера", "наушников", "динамика", "динамиков", "телевизора", "эквалайзер", "какая",
        "почему",
    ];
    if w.iter().any(|t| BLOCK_WORDS.contains(t)) {
        return VolumeCommand::default();
    }
    if w.len() > 1 && w[0] == "громкость" && (w[1] == "сколько" || w[1] == "сейчас") {
        return VolumeCommand::default();
    }

    if w.first() == Some(&"пожалуйста") {
        w.remove(0);
    }
    if w.last() == Some(&"пожалуйста") {
        w.pop();
    }
    if w.first() == Some(&"а") {
        w.remove(0);
    }
    if w.first() == Some(&"если") {
        w.remove(0);
    }
    if w.is_empty() {
        return VolumeCommand::default();
    }
    if w.len() >= 3 && w[1] == "пожалуйста" {
        w.remove(1);
    }

    let mut direction = 0i32;
    let mut verb = false;
    let mut set = false;
    let mut noun = false;

    match w[0] {
        "сделай" | "сделать" | "поставь" | "установи" | "выстави" => {
            verb = true;
            set = true;
            w.remove(0);
        }
        "увеличь" | "прибавь" | "добавь" | "подними" => {
            verb = true;
            direction = 1;
            w.remove(0);
        }
        "уменьши" | "убавь" | "сбавь" | "снизь" | "понизь" => {
            verb = true;
            direction = -1;
            w.remove(0);
        }
        _ => {}
    }

    if matches!(w.first(), Some(&"громкость" | &"звук")) {
        noun = true;
        w.remove(0);
    }

    let mut music = false;
    if (set || direction != 0) && matches!(w.first(), Some(&"музыку" | &"колонку")) {
        music = true;
        w.remove(0);
    }

    if let Some(&first) = w.first() {
        if matches!(first, "громче" | "погромче" | "тише" | "потише") {
            let d = if matches!(first, "громче" | "погромче") {
                1
            } else {
                -1
            };
            if direction != 0 && direction != d {
                return VolumeCommand {
                    operation: VolumeOperation::Clarify,
                    amount: 0,
                };
            }
            direction = d;
            w.remove(0);
        } else if music && direction == 0 {
            return VolumeCommand::default();
        }
    } else if music && direction == 0 {
        return VolumeCommand::default();
    }

    if !noun && matches!(w.first(), Some(&"громкость" | &"звук")) {
        noun = true;
        w.remove(0);
    }
    if !noun && direction != 0 && w.first() == Some(&"музыку") {
        music = true;
        w.remove(0);
    }
    if !noun && direction == 0 {
        return VolumeCommand::default();
    }
    if verb && !noun && !music && !text.contains("громче") && !text.contains("тише") {
        return VolumeCommand::default();
    }
    if w.is_empty() {
        return if direction != 0 {
            VolumeCommand {
                operation: VolumeOperation::Relative,
                amount: direction * VOICE_VOLUME_STEP,
            }
        } else {
            VolumeCommand {
                operation: VolumeOperation::Clarify,
                amount: 0,
            }
        };
    }
    if matches!(w[0], "в" | "наполовину" | "максимум" | "минимум") {
        return VolumeCommand::default();
    }

    let mut to = false;
    let mut by = false;
    if w[0] == "до" {
        to = true;
        w.remove(0);
    } else if w[0] == "на" {
        by = true;
        w.remove(0);
    }

    if matches!(w.last(), Some(&"процент" | &"процента" | &"процентов")) {
        w.pop();
    } else if matches!(w.last(), Some(&"пунктов" | &"пункта" | &"пункт")) {
        w.pop();
        if matches!(w.last(), Some(&"процентных" | &"процентный")) {
            w.pop();
        }
    }

    let Some(amount) = parse_volume_number(&w) else {
        const QTY_WORDS: &[&str] = &[
            "или", "либо", "минус", "плюс", "процентных", "процентный", "процентов", "процента",
            "процент", "дробь", "запятая", "точка", "целая", "десятая", "сотая", "тысяча",
            "тысячу", "тысяч", "тысячи", "полтора", "половина", "с", "половиной", "целых",
            "десятых", "сотых", "сколько", "то", "примерно", "около", "от", "до",
        ];
        for t in &w {
            let numeric = !t.is_empty()
                && (t.as_bytes()[0].is_ascii_digit()
                    || t.starts_with('-')
                    || t.starts_with('+'));
            if !numeric && volume_number_word(t).is_none() && !QTY_WORDS.contains(t) {
                return VolumeCommand::default();
            }
        }
        return VolumeCommand {
            operation: VolumeOperation::Clarify,
            amount: 0,
        };
    };

    if direction != 0 && !to && !by {
        return VolumeCommand {
            operation: VolumeOperation::Clarify,
            amount: 0,
        };
    }
    if by && direction == 0 && !set {
        return VolumeCommand {
            operation: VolumeOperation::Clarify,
            amount: 0,
        };
    }
    if direction != 0 && !to {
        VolumeCommand {
            operation: VolumeOperation::Relative,
            amount: direction * amount,
        }
    } else {
        VolumeCommand {
            operation: VolumeOperation::Absolute,
            amount,
        }
    }
}

pub fn volume_command_args(command: VolumeCommand) -> Value {
    match command.operation {
        VolumeOperation::Absolute => json!({ "percent": command.amount }),
        VolumeOperation::Relative => json!({ "deltaPercent": command.amount }),
        _ => json!({}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_command_russian_words_and_numbers() {
        assert_eq!(
            parse_volume_command("громкость сорок", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Absolute,
                amount: 40,
            }
        );
        assert_eq!(
            parse_volume_command("Атри, громкость сорок пять процентов", "атри/алиса"),
            VolumeCommand {
                operation: VolumeOperation::Absolute,
                amount: 45,
            }
        );
        assert_eq!(
            parse_volume_command("громче на 15", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Relative,
                amount: 15,
            }
        );
        assert_eq!(
            parse_volume_command("сделай, пожалуйста, потише", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Relative,
                amount: -VOICE_VOLUME_STEP,
            }
        );
        assert_eq!(
            parse_volume_command("убавь звук на десять процентов", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Relative,
                amount: -10,
            }
        );
        assert_eq!(
            parse_volume_command("сделай громче до 60", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Absolute,
                amount: 60,
            }
        );
        assert_eq!(
            parse_volume_command("громкость сто", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Absolute,
                amount: 100,
            }
        );
        assert_eq!(
            parse_volume_command("громкость ноль", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Absolute,
                amount: 0,
            }
        );
        assert_eq!(
            parse_volume_command("громкость", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Clarify,
                amount: 0,
            }
        );
        assert_eq!(
            parse_volume_command("громче 20", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Clarify,
                amount: 0,
            }
        );
        assert_eq!(
            parse_volume_command("громкость телевизора 30", "атри"),
            VolumeCommand::default()
        );
        assert_eq!(
            parse_volume_command("громкость \"40\"", "атри"),
            VolumeCommand::default()
        );
        assert_eq!(
            parse_volume_command("громкость сколько сейчас", "атри"),
            VolumeCommand::default()
        );
        assert_eq!(
            parse_volume_command("громкость на 150", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Clarify,
                amount: 0,
            }
        );
        assert_eq!(
            parse_volume_command("громкость .5", "атри"),
            VolumeCommand {
                operation: VolumeOperation::Clarify,
                amount: 0,
            }
        );
        assert_eq!(
            volume_command_args(VolumeCommand {
                operation: VolumeOperation::Absolute,
                amount: 40,
            }),
            json!({ "percent": 40 })
        );
        assert_eq!(
            volume_command_args(VolumeCommand {
                operation: VolumeOperation::Relative,
                amount: -15,
            }),
            json!({ "deltaPercent": -15 })
        );
    }

    #[test]
    fn valid_volume_request_enforces_local_and_remote_contracts() {
        assert!(valid_volume_request(&json!({ "percent": 42 }), true));
        assert!(valid_volume_request(&json!({ "deltaPercent": -15 }), true));
        assert!(!valid_volume_request(&json!({ "percent": 42, "deltaPercent": 5 }), true));
        assert!(!valid_volume_request(&json!({ "percent": 101 }), true));
        assert!(!valid_volume_request(&json!({ "percent": 12.5 }), true));

        assert!(valid_volume_request(&json!({ "percent": 50, "target": "woofer" }), false));
        assert!(valid_volume_request(&json!({ "direction": "up", "steps": 3 }), false));
        assert!(valid_volume_request(&json!({ "direction": "mute" }), false));
        assert!(!valid_volume_request(&json!({ "direction": "mute", "steps": 1 }), false));
        assert!(!valid_volume_request(&json!({ "deltaPercent": 10 }), false));
    }

    #[test]
    fn speech_decimator_has_3_to_1_ratio_and_unit_dc_gain() {
        let mut dec = SpeechDecimator::new();
        let mut outputs = Vec::new();
        for _ in 0..180 {
            if let Some(y) = dec.push(1.0) {
                outputs.push(y);
            }
        }
        assert_eq!(outputs.len(), 60);
        let steady = *outputs.last().unwrap();
        assert!((steady - 1.0).abs() < 0.01, "expected DC gain ~1.0, got {steady}");
    }

    #[test]
    fn render_reference_queues_reads_and_respects_epoch() {
        let rr = RenderReference::new();
        rr.begin(1);
        let stereo = vec![1000i16; 960 * 2]; // 960 stereo frames -> 320 @ 16 kHz
        rr.write(Some(&stereo), 960, 100);
        let mut out = vec![0.0f32; 400];
        let n = rr.read(&mut out, 1, 150);
        assert_eq!(n, 320);
        assert_eq!(&out[320..], &vec![0.0f32; 80][..]);

        // Epoch mismatch clears buffered audio
        rr.write(Some(&stereo), 960, 160);
        let n_stale = rr.read(&mut out, 2, 170);
        assert_eq!(n_stale, 0);

        // Age expiry clears buffered audio
        rr.begin(3);
        rr.write(Some(&stereo), 960, 1000);
        assert_eq!(rr.read(&mut out, 3, 1300), 0);
    }

    #[test]
    fn render_alignment_stays_idle_on_silence_and_resets() {
        let mut ra = RenderAlignment::new();
        let mic = vec![0.0f32; 320];
        let mut ref_buf = vec![0.0f32; 320];
        ra.process(&mic, &mut ref_buf);
        assert_eq!(ra.delay_ms(), 0);
        assert!(!ra.settled());
        assert_eq!(ra.shift_ms(), 0);
        ra.reset();
        assert_eq!(ra.delay_ms(), 0);
    }

    #[test]
    fn music_speech_gate_holds_commands_and_handles_tools() {
        let mut gate = MusicSpeechGate::new();
        assert!(gate.holding());
        gate.transcript("какая сегодня погода");
        assert!(!gate.holding());

        gate.reset();
        gate.transcript("включи следующую песню");
        assert!(gate.holding());
        assert!(gate.stash(LiveEvent {
            audio: vec![1, 2, 3],
            text: "ok".to_string(),
        }));
        gate.tools(&[ToolCall {
            name: "plugin_ma_next".to_string(),
        }]);
        assert!(gate.holding());
        assert!(gate.release().is_empty());

        gate.reset();
        gate.allow_reply();
        assert!(!gate.holding());
        assert!(!gate.stash(LiveEvent {
            audio: vec![0; MusicSpeechGate::MAX_BYTES + 1],
            text: String::new(),
        }));
    }

    #[test]
    fn ma_reply_policy_handles_confirmed_failed_and_dislike() {
        let ok_res = ma_reply_policy(
            "plugin_ma_like",
            &json!({}),
            json!({ "ok": true, "json": { "ok": true, "accepted": true } }),
        );
        assert_eq!(ok_res["silent"], true);
        assert_eq!(ok_res["stopSession"], true);

        let fail_res = ma_reply_policy(
            "plugin_ma_dislike",
            &json!({}),
            json!({ "ok": true, "json": { "ok": false, "rating_confirmed": true } }),
        );
        assert_eq!(fail_res["ok"], false);
        assert_eq!(fail_res["silent"], false);
        assert!(fail_res["error"].as_str().unwrap().contains("Дизлайк"));

        let dislike_ack = ma_reply_policy(
            "plugin_ma_dislike",
            &json!({}),
            json!({
                "ok": true,
                "json": {
                    "ok": true,
                    "confirmed": true,
                    "confirmationText": "Дизлайк поставлен"
                }
            }),
        );
        assert_eq!(dislike_ack["silent"], false);
        assert_eq!(dislike_ack["confirmationText"], "Дизлайк поставлен");

        assert!(music_mutation_tool("music_control", &json!({ "action": "pause" })));
        assert!(!music_mutation_tool("music_control", &json!({ "action": "status" })));
    }

    #[test]
    fn ota_health_and_trial_helpers() {
        assert_eq!(normalize_firmware_version("  v1.20.12 \n"), "1.20.12");
        assert_eq!(format_daemon_ready_marker(42, "v1.20.12"), "42 1.20.12\n");
        assert_eq!(format_daemon_ready_marker(42, ""), "42\n");
        assert_eq!(
            parse_daemon_ready_marker("42 v1.20.12\n"),
            Some((42, "1.20.12".to_string()))
        );
        assert_eq!(parse_daemon_ready_marker("42\n"), Some((42, String::new())));
        assert_eq!(parse_daemon_ready_marker("0 1.0"), None);
        assert!(ready_marker_matches_version("42 1.20.12", "v1.20.12"));
        assert!(!ready_marker_matches_version("42 1.20.11", "1.20.12"));
        assert!(should_show_post_ota_wizard("v1.20.12", "1.20.12"));
        assert!(!should_show_post_ota_wizard("1.20.12", "1.20.11"));

        let err = parse_last_ota_error("Ошибка обновления", 11);
        assert!(err.ends_with("..."));
        assert!(needs_boot_apk_repair(true, false, "", "abc"));
        assert!(!needs_boot_apk_repair(false, false, "", "abc"));
        assert!(!needs_boot_apk_repair(true, true, "", "abc"));
        assert!(needs_boot_apk_repair(true, true, "def", "abc"));

        assert!(!should_flag_ota_apk_component(true, "", "", 1));
        assert!(should_flag_ota_apk_component(true, "a", "a", 0));
        assert!(should_flag_ota_apk_component(false, "", "b", 1));
        assert!(!should_flag_ota_apk_component(false, "", "b", 0));
        assert!(should_flag_ota_apk_component(false, "a", "b", 0));

        assert_eq!(OTA_TRIAL_PATH, "/data/local/openstation/ota_trial");
        assert!(OTA_TRIAL_PREPARE.contains("prepare_previous"));
        assert!(OTA_TRIAL_GUARD.contains("restore_manifest"));
    }
}
