mod gemini_live;
use gemini_live::LiveSession;

mod speaker_id;
use atri_plugin_sdk::assistant_policies::{voice_stop_target, VoiceStopTarget};
use speaker_id::VoiceprintStore;
use atri_plugin_sdk::{
    bus_channel, load_plugin_settings, run_service_plugin, BusSender, AtriMessage, AtriPlugin,
    MSG_AUDIO_OUTPUT_END, MSG_AUDIO_OUTPUT_START, MSG_RECORD_BEGIN,
    MSG_RECORD_END, MSG_STOP, MSG_UTTERANCE, MSG_WAKEWORD,
};
use serde_json::json;
use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::raw::{c_char, c_float, c_int, c_void};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tracing::{error, info, warn};

const SR: usize = 16000;
const FRAME_SAMPLES: usize = 512; // 32 ms @ 16 kHz
const MONO_FRAME_BYTES: usize = FRAME_SAMPLES * 2; // 1024 B
const DUAL_FRAME_BYTES: usize = MONO_FRAME_BYTES * 2; // 2048 B interleaved (vqe_0, vqe_bnr_0)
const PRE_ROLL_FRAMES: usize = 12; // 384 ms bounded pre-roll
const MAX_UTTERANCE_BYTES: usize = SR * 2 * 6; // 6 s hard upper bound (192 KiB)
const ACTIVE_WINDOW_SECS: u64 = 5;

const VOSK_LIB_PATHS: &[&str] = &[
    "/usr/lib/atrios/libvosk.so",
    "/usr/lib/libvosk.so",
    "/usr/lib/aarch64-linux-gnu/libvosk.so",
];
const VOSK_MODEL_PATHS: &[&str] = &[
    "/usr/share/atrios/models/vosk-model-small-ru",
    "/var/lib/atrios/models/vosk-model-small-ru",
];

const STATION_SPOTTER_BIN: &str = "/usr/lib/atrios/atri-spotter-host";
const STATION_SPOTTER_LIBRARY_DIR: &str = "/usr/lib/atrios/android-runtime";
const STATION_COMMAND_MODEL_DIR: &str = "/usr/share/atrios/models/spotter/command";
const STATION_ATRI_WAKE_MODEL_DIR: &str = "/usr/share/atrios/models/spotter/activation/atri";
const STATION_ALISA_WAKE_MODEL_DIR: &str = "/usr/share/atrios/models/spotter/activation/alisa";
const OWW_SPOTTER_BIN: &str = "/usr/lib/atrios/atri-oww-host";
const OWW_ATRI_MODEL_DIR: &str = "/usr/share/atrios/models/oww";
const OWW_ATRI_MODEL_FILE: &str = "/usr/share/atrios/models/oww/atri_stage1.onnx";

struct StationCommandSpotter {
    child: Child,
    input: ChildStdin,
    events: Receiver<String>,
}

impl StationCommandSpotter {
    fn spawn() -> Result<Self, String> {
        Self::spawn_with_model(STATION_COMMAND_MODEL_DIR)
    }

    fn spawn_with_model(model_dir: &str) -> Result<Self, String> {
        let settings = load_plugin_settings("atri-listener");
        let oww_th_pct = settings
            .get("oww_threshold")
            .and_then(|v| v.as_i64())
            .unwrap_or(34)
            .clamp(20, 85);
        let oww_th_str = format!("{:.2}", (oww_th_pct as f32) / 100.0);
        let use_oww = model_dir == STATION_ATRI_WAKE_MODEL_DIR
            && std::path::Path::new(OWW_SPOTTER_BIN).is_file()
            && std::path::Path::new(OWW_ATRI_MODEL_FILE).is_file();
        let (bin_path, eff_dir) = if use_oww {
            (OWW_SPOTTER_BIN, OWW_ATRI_MODEL_DIR)
        } else {
            (STATION_SPOTTER_BIN, model_dir)
        };
        let mut child = Command::new(bin_path)
            .env("LD_LIBRARY_PATH", if use_oww { "/usr/lib/atrios" } else { STATION_SPOTTER_LIBRARY_DIR })
            .env("ATRI_SPOTTER_MODEL_DIR", eff_dir)
            .env("ATRI_OWW_THRESHOLD", &oww_th_str)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("station spotter spawn failed: {e}"))?;
        let input = child.stdin.take().ok_or("station spotter stdin unavailable")?;
        let stdout = child.stdout.take().ok_or("station spotter stdout unavailable")?;
        let (tx, events) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if tx.send(line.trim().to_string()).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(format!("ERROR stdout: {e}"));
                        break;
                    }
                }
            }
        });
        match events.recv_timeout(Duration::from_secs(5)) {
            Ok(line) if line == "READY" => {
                info!(model_dir = eff_dir, engine = if use_oww { "openWakeWord-ONNX" } else { "OEM-Kaldi" }, "wake/command spotter loaded (16 kHz)");
            }
            Ok(line) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("station spotter startup failed: {line}"));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("station spotter did not become ready: {e}"));
            }
        }
        Ok(Self { child, input, events })
    }

    fn poll(&mut self) -> (Vec<String>, bool) {
        let mut lines = Vec::new();
        let mut failed = false;
        loop {
            match self.events.try_recv() {
                Ok(line) => {
                    if line.starts_with("ERROR ") {
                        failed = true;
                    }
                    lines.push(line);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    failed = true;
                    lines.push("ERROR host output closed".into());
                    break;
                }
            }
        }
        if !failed {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    failed = true;
                    lines.push(format!("ERROR host exited ({status})"));
                }
                Err(e) => {
                    failed = true;
                    lines.push(format!("ERROR host status: {e}"));
                }
                Ok(None) => {}
            }
        }
        (lines, failed)
    }

    fn feed(&mut self, frame: &[u8]) -> Result<(), String> {
        self.input.write_all(frame).map_err(|e| format!("station spotter input failed: {e}"))?;
        Ok(())
    }
}

impl Drop for StationCommandSpotter {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

fn wake_spotter_model_dir(wake_word: &str) -> Option<&'static str> {
    match normalize_ru(wake_word).as_str() {
        "атри" => Some(STATION_ATRI_WAKE_MODEL_DIR),
        "алиса" => Some(STATION_ALISA_WAKE_MODEL_DIR),
        _ => None,
    }
}

fn canonical_fast_command(text: &str) -> Option<&'static str> {
    match normalize_ru(text).as_str() {
        "стоп" | "хватит" | "замолчи" | "отмена" | "прекрати" => Some("стоп"),
        "пауза" | "на паузу" | "поставь на паузу" => Some("пауза"),
        "дальше" | "следующий" | "следующая" | "следующую" | "следующий трек" | "следующая песня" => Some("дальше"),
        "назад" | "предыдущий" | "предыдущая" | "предыдущую" | "прошлый трек" | "прошлую песню" => Some("назад"),
        "тише" | "потише" => Some("тише"),
        "громче" | "погромче" => Some("громче"),
        "продолжи" | "продолжай" | "играй" | "возобнови" => Some("продолжи"),
        "лайк" | "лайкни" | "нравится" => Some("лайк"),
        "дизлайк" | "не нравится" => Some("дизлайк"),
        "включи блютуз" | "блютуз включи" => Some("включи блютуз"),
        "выключи блютуз" | "блютуз выключи" => Some("выключи блютуз"),
        _ => None,
    }
}

fn wake_vosk_allows_atri(vosk_text: &str) -> bool {
    let norm = normalize_ru(vosk_text);
    if norm.is_empty() {
        // Quiet whisper or OOV "Атри" not recognized as any Russian word -> allow!
        return true;
    }
    let words: Vec<&str> = norm.split_whitespace().collect();
    if words.len() > 2 {
        // Multi-word phrase like "а три хлеба" or conversational speech -> reject!
        return false;
    }
    // Because "атри" is OOV in vosk-model-small-ru, real "Атри" can decode to
    // unpredictable short in-vocab guesses ("а три", "а при", "три", "кадре", etc.),
    // whereas real Russian confusables are in-vocabulary and decode deterministically.
    // Use a confusable stem/prefix denylist instead of a brittle whitelist.
    const DENY_PREFIXES: &[&str] = &[
        "протр", "затр", "натр", "сотр", "остр", "спектр", "костр", "хитр", "стар",
        "выдр", "смотр", "патр", "атриум", "атрибут", "актрис", "аттракц", "матриц",
        "витрин", "интриг", "экстрим", "метр", "литр", "центр", "быстр", "завтр",
        "сестр", "театр", "фильтр", "ветр", "утр", "трист", "тридц", "тринад",
        "трижд", "трибун", "триумф", "электр", "адрес", "квадр", "матрас",
        "контрол", "контракт", "инструк", "инструм", "министр", "оркестр",
        "регистр", "семестр", "демонстр", "тракт", "трансп", "трафик", "тренир",
        "тревог", "требов", "традиц", "тренер", "тролл", "трудн", "отряд",
        "отрас", "отрез", "отриц", "отрав", "отрыв", "отраж", "хлеб", "кастр",
        "пестр", "шустр", "люстр", "астри", "утри", "вытр", "потр", "растр",
        "перетр", "дотр", "оттр", "втр", "стер", "стир", "трико", "триум",
        "дальш", "пауз", "играй", "назад", "продолж", "следующ", "предыдущ",
        "тише", "громч", "стоп", "хватит", "замолч", "прекрат", "лайк",
    ];
    for w in &words {
        if DENY_PREFIXES.iter().any(|p| w.starts_with(p)) {
            return false;
        }
    }
    true
}

fn recent_command_matches(recent: &Option<(String, Instant)>, text: &str) -> bool {
    let Some((command, at)) = recent else { return false };
    at.elapsed() <= Duration::from_millis(1800)
        && canonical_fast_command(text).map(|c| c == command).unwrap_or(false)
}

const FAST_GRAMMAR: &str = r#"[
    "окей атри", "о кей атри", "ок атри", "окей а три", "окей отри", "окей атли",
    "окей арти", "окей одри",
    "атри", "а три", "алиса",
    "атриум", "атри ум", "а три ум", "натрий", "астры", "утро", "отряд", "смотри",
    "атли", "отли", "отри", "атре", "атрий", "атрия", "арти", "одри",
    "стоп", "хватит", "замолчи", "отмена", "тише", "потише", "громче", "погромче",
    "дальше", "следующий", "назад", "пауза", "продолжи", "играй", "лайк", "лайкни",
    "дизлайк", "нравится", "не нравится", "включи блютуз", "выключи блютуз", "привет", "время", "[unk]"
]"#;

const PRIMARY_WAKES: &[&str] = &["атри", "а три", "atri", "алиса", "alice"];
const FUZZY_WAKES: &[&str] = &[
    "атли", "отли", "отри", "атре", "атрий", "атрия", "арти", "адри", "одри", "атры",
];
const STOP_WORDS: &[&str] = &["стоп", "хватит", "замолчи", "отмена", "прекрати", "пока"];
const QUICK_WORDS: &[&str] = &[
    "тише",
    "потише",
    "громче",
    "погромче",
    "дальше",
    "следующий",
    "назад",
    "пауза",
    "продолжи",
    "играй",
    "лайк",
    "лайкни",
    "нравится",
    "дизлайк",
    "не нравится",
    "включи блютуз",
    "выключи блютуз",
];

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}
const RTLD_NOW: c_int = 2;

type VoskResultFn = unsafe extern "C" fn(*mut c_void) -> *const c_char;

struct VoskEngine {
    model: *mut c_void,
    rec_fast: *mut c_void,
    rec_full: *mut c_void,
    accept: unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_int,
    final_res: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    reset: unsafe extern "C" fn(*mut c_void),
    result_res: Option<VoskResultFn>,
    partial_res: Option<VoskResultFn>,
    fast_stream_text: String,
    fast_stream_confidence_sum: f32,
    fast_stream_confidence_count: u32,
    fast_stream_incomplete: bool,
    full_stream_text: String,
    full_stream_confidence_sum: f32,
    full_stream_confidence_count: u32,
    full_stream_incomplete: bool,
}

unsafe impl Send for VoskEngine {}

impl VoskEngine {
    fn load() -> Result<Self, String> {
        let mut handle = std::ptr::null_mut();
        for p in VOSK_LIB_PATHS {
            let c = CString::new(*p).unwrap();
            let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW) };
            if !h.is_null() {
                handle = h;
                break;
            }
        }
        if handle.is_null() {
            return Err("libvosk.so not found".into());
        }
        macro_rules! sym {
            ($name:expr) => {{
                let c = CString::new($name).unwrap();
                let ptr = dlsym(handle, c.as_ptr());
                if ptr.is_null() {
                    return Err(format!("missing symbol {}", $name));
                }
                ptr
            }};
        }
        let set_log: unsafe extern "C" fn(c_int) = unsafe { std::mem::transmute(sym!("vosk_set_log_level")) };
        let model_new: unsafe extern "C" fn(*const c_char) -> *mut c_void =
            unsafe { std::mem::transmute(sym!("vosk_model_new")) };
        let rec_new: unsafe extern "C" fn(*mut c_void, c_float) -> *mut c_void =
            unsafe { std::mem::transmute(sym!("vosk_recognizer_new")) };
        let rec_new_grm: unsafe extern "C" fn(*mut c_void, c_float, *const c_char) -> *mut c_void =
            unsafe { std::mem::transmute(sym!("vosk_recognizer_new_grm")) };
        let accept = unsafe { std::mem::transmute(sym!("vosk_recognizer_accept_waveform")) };
        let final_res = unsafe { std::mem::transmute(sym!("vosk_recognizer_final_result")) };
        let reset = unsafe { std::mem::transmute(sym!("vosk_recognizer_reset")) };
        let result_name = CString::new("vosk_recognizer_result").unwrap();
        let result_ptr = unsafe { dlsym(handle, result_name.as_ptr()) };
        let result_res = if result_ptr.is_null() {
            None
        } else {
            Some(unsafe { std::mem::transmute_copy(&result_ptr) })
        };
        let partial_name = CString::new("vosk_recognizer_partial_result").unwrap();
        let partial_ptr = unsafe { dlsym(handle, partial_name.as_ptr()) };
        let partial_res = if partial_ptr.is_null() {
            None
        } else {
            Some(unsafe { std::mem::transmute_copy(&partial_ptr) })
        };

        unsafe { set_log(-1) };
        let mut model = std::ptr::null_mut();
        for mp in VOSK_MODEL_PATHS {
            if std::path::Path::new(mp).is_dir() {
                let c = CString::new(*mp).unwrap();
                model = unsafe { model_new(c.as_ptr()) };
                if !model.is_null() {
                    break;
                }
            }
        }
        if model.is_null() {
            return Err("vosk-model-small-ru not found".into());
        }
        let grm = CString::new(FAST_GRAMMAR).unwrap();
        let rec_fast = unsafe { rec_new_grm(model, SR as c_float, grm.as_ptr()) };
        let rec_full = unsafe { rec_new(model, SR as c_float) };
        if rec_fast.is_null() || rec_full.is_null() {
            return Err("failed to create Vosk recognizers".into());
        }
        let set_words_name = CString::new("vosk_recognizer_set_words").unwrap();
        let set_words_ptr = unsafe { dlsym(handle, set_words_name.as_ptr()) };
        if !set_words_ptr.is_null() {
            let set_words: unsafe extern "C" fn(*mut c_void, c_int) =
                unsafe { std::mem::transmute_copy(&set_words_ptr) };
            unsafe {
                set_words(rec_fast, 1);
                set_words(rec_full, 1);
            }
        }
        Ok(Self {
            model,
            rec_fast,
            rec_full,
            accept,
            final_res,
            reset,
            result_res,
            partial_res,
            fast_stream_text: String::new(),
            fast_stream_confidence_sum: 0.0,
            fast_stream_confidence_count: 0,
            fast_stream_incomplete: false,
            full_stream_text: String::new(),
            full_stream_confidence_sum: 0.0,
            full_stream_confidence_count: 0,
            full_stream_incomplete: false,
        })
    }

    fn decode_with_confidence(&mut self, rec: *mut c_void, pcm: &[u8]) -> (String, Option<f32>) {
        if pcm.is_empty() {
            return (String::new(), None);
        }
        unsafe {
            (self.reset)(rec);
            (self.accept)(rec, pcm.as_ptr() as *const c_char, pcm.len() as c_int);
            parse_vosk_output((self.final_res)(rec), "text")
        }
    }

    fn reset_fast_stream(&mut self) {
        unsafe { (self.reset)(self.rec_fast) };
        self.fast_stream_text.clear();
        self.fast_stream_confidence_sum = 0.0;
        self.fast_stream_confidence_count = 0;
        self.fast_stream_incomplete = self.partial_res.is_none();
    }

    fn feed_fast_stream(&mut self, pcm: &[u8]) -> Option<String> {
        if pcm.is_empty() {
            return None;
        }
        let partial = self.partial_res?;
        let accepted = unsafe {
            (self.accept)(self.rec_fast, pcm.as_ptr() as *const c_char, pcm.len() as c_int)
        };
        if accepted < 0 {
            self.fast_stream_incomplete = true;
            return None;
        }
        if accepted > 0 {
            if let Some(result) = self.result_res {
                let (text, confidence) = unsafe {
                    parse_vosk_output(result(self.rec_fast), "text")
                };
                append_stream_segment(&mut self.fast_stream_text, &text);
                if let Some(score) = confidence {
                    self.fast_stream_confidence_sum += score;
                    self.fast_stream_confidence_count += 1;
                }
            } else {
                // If the Vosk build lacks per-segment results, use the one-shot path
                // at the end instead of silently losing text before an endpoint.
                self.fast_stream_incomplete = true;
            }
        }
        let (partial_text, _) = unsafe { parse_vosk_output(partial(self.rec_fast), "partial") };
        let mut live_text = self.fast_stream_text.clone();
        append_stream_segment(&mut live_text, &partial_text);
        Some(live_text)
    }

    fn finish_fast_stream(&mut self) -> Option<(String, Option<f32>)> {
        if self.fast_stream_incomplete {
            self.reset_fast_stream();
            return None;
        }
        let (tail, tail_confidence) = unsafe {
            parse_vosk_output((self.final_res)(self.rec_fast), "text")
        };
        append_stream_segment(&mut self.fast_stream_text, &tail);
        if let Some(score) = tail_confidence {
            self.fast_stream_confidence_sum += score;
            self.fast_stream_confidence_count += 1;
        }
        let confidence = (self.fast_stream_confidence_count > 0).then(|| {
            self.fast_stream_confidence_sum / self.fast_stream_confidence_count as f32
        });
        let result = (self.fast_stream_text.clone(), confidence);
        self.reset_fast_stream();
        Some(result)
    }

    /// Stage-3 open-vocabulary wake verifier: decodes the last ~1.45s of PCM with
    /// the full 100k-word Russian Vosk model (already resident in RAM) so any real
    /// confusable Russian word (протри, спектры, острый, патрик, смотри, выдра, костры,
    /// хитрый, старый, аттракцион, а три хлеба, etc.) is rejected immediately.
    fn verify_wake_open_vocab(&mut self, pcm_bytes: &[u8]) -> String {
        unsafe { (self.reset)(self.rec_full) };
        for chunk in pcm_bytes.chunks(4096) {
            unsafe {
                (self.accept)(self.rec_full, chunk.as_ptr() as *const c_char, chunk.len() as c_int);
            }
        }
        let raw = unsafe {
            let ptr = (self.final_res)(self.rec_full);
            if ptr.is_null() {
                String::new()
            } else {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            }
        };
        unsafe { (self.reset)(self.rec_full) };
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
        parsed
            .get("text")
            .and_then(|v| v.as_str())
            .map(normalize_ru)
            .unwrap_or_default()
    }

    fn reset_full_stream(&mut self) {
        unsafe { (self.reset)(self.rec_full) };
        self.full_stream_text.clear();
        self.full_stream_confidence_sum = 0.0;
        self.full_stream_confidence_count = 0;
        self.full_stream_incomplete = false;
    }

    fn feed_full_stream(&mut self, pcm: &[u8]) -> (bool, String) {
        if pcm.is_empty() || self.full_stream_incomplete {
            return (false, self.full_stream_text.clone());
        }
        let accepted = unsafe {
            (self.accept)(self.rec_full, pcm.as_ptr() as *const c_char, pcm.len() as c_int)
        };
        if accepted < 0 {
            self.full_stream_incomplete = true;
            return (false, self.full_stream_text.clone());
        }
        let mut endpointed = false;
        if accepted > 0 {
            if let Some(result) = self.result_res {
                let (text, confidence) = unsafe {
                    parse_vosk_output(result(self.rec_full), "text")
                };
                append_stream_segment(&mut self.full_stream_text, &text);
                if let Some(score) = confidence {
                    self.full_stream_confidence_sum += score;
                    self.full_stream_confidence_count += 1;
                }
                if !self.full_stream_text.trim().is_empty() {
                    endpointed = true;
                }
            } else {
                self.full_stream_incomplete = true;
            }
        }
        let mut live = self.full_stream_text.clone();
        if !endpointed {
            if let Some(partial) = self.partial_res {
                let (partial_text, _) = unsafe { parse_vosk_output(partial(self.rec_full), "partial") };
                append_stream_segment(&mut live, &partial_text);
            }
        }
        (endpointed, live)
    }

    fn finish_full_stream(&mut self) -> Option<(String, Option<f32>)> {
        if self.full_stream_incomplete {
            self.reset_full_stream();
            return None;
        }
        let (tail, tail_confidence) = unsafe {
            parse_vosk_output((self.final_res)(self.rec_full), "text")
        };
        append_stream_segment(&mut self.full_stream_text, &tail);
        if let Some(score) = tail_confidence {
            self.full_stream_confidence_sum += score;
            self.full_stream_confidence_count += 1;
        }
        let confidence = (self.full_stream_confidence_count > 0).then(|| {
            self.full_stream_confidence_sum / self.full_stream_confidence_count as f32
        });
        let result = (self.full_stream_text.clone(), confidence);
        self.reset_full_stream();
        Some(result)
    }

    fn decode(&mut self, rec: *mut c_void, pcm: &[u8]) -> String {
        self.decode_with_confidence(rec, pcm).0
    }

    fn decode_fast_with_confidence(&mut self, pcm: &[u8]) -> (String, Option<f32>) {
        let _ = self.model;
        self.decode_with_confidence(self.rec_fast, pcm)
    }

    fn decode_full(&mut self, pcm: &[u8]) -> String {
        self.decode(self.rec_full, pcm)
    }

    fn decode_full_with_confidence(&mut self, pcm: &[u8]) -> (String, Option<f32>) {
        self.decode_with_confidence(self.rec_full, pcm)
    }
}

unsafe fn parse_vosk_output(raw: *const c_char, text_field: &str) -> (String, Option<f32>) {
    if raw.is_null() {
        return (String::new(), None);
    }
    let raw_text = CStr::from_ptr(raw).to_string_lossy();
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw_text) else {
        return (String::new(), None);
    };
    let text = value.get(text_field)
        .and_then(|field| field.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    let scores = value.get("result")
        .and_then(|result| result.as_array())
        .into_iter()
        .flatten()
        .filter_map(|word| word.get("conf").and_then(|score| score.as_f64()))
        .filter(|score| score.is_finite())
        .map(|score| score.clamp(0.0, 1.0) as f32);
    let (sum, count) = scores.fold((0.0f32, 0u32), |(sum, count), score| (sum + score, count + 1));
    (text, (count > 0).then_some(sum / count as f32))
}

fn append_stream_segment(target: &mut String, segment: &str) {
    if !segment.is_empty() {
        if !target.is_empty() {
            target.push(' ');
        }
        target.push_str(segment);
    }
}

pub fn deinterleave_dual_vqe(stereo: &[u8], use_bnr: bool) -> Vec<u8> {
    let samples = stereo.len() / 4;
    let mut out = Vec::with_capacity(samples * 2);
    for frame in stereo.chunks_exact(4) {
        if use_bnr {
            out.extend_from_slice(&frame[2..4]);
        } else {
            out.extend_from_slice(&frame[0..2]);
        }
    }
    out
}

pub fn frame_rms(pcm: &[u8]) -> f32 {
    let n = pcm.len() / 2;
    if n == 0 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    for c in pcm.chunks_exact(2) {
        let s = i16::from_le_bytes([c[0], c[1]]) as f64;
        sum += s * s;
    }
    (sum / n as f64).sqrt() as f32
}

pub fn boost_whisper_pcm(pcm: &[u8]) -> Vec<u8> {
    let rms = frame_rms(pcm) / 32768.0;
    if rms <= 0.0008 || rms >= 0.075 {
        return pcm.to_vec();
    }
    let gain = (0.10 / rms).min(28.0);
    let mut out = Vec::with_capacity(pcm.len());
    for c in pcm.chunks_exact(2) {
        let s = i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0;
        let boosted = ((s * gain).tanh() * 32767.0).clamp(-32768.0, 32767.0) as i16;
        out.extend_from_slice(&boosted.to_le_bytes());
    }
    out
}

pub fn scale_pcm_gain(pcm: &[u8], gain: f32) -> Vec<u8> {
    if gain <= 1.05 {
        return pcm.to_vec();
    }
    let mut out = Vec::with_capacity(pcm.len());
    for c in pcm.chunks_exact(2) {
        let s = i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0;
        let scaled = ((s * gain).tanh() * 32767.0).clamp(-32768.0, 32767.0) as i16;
        out.extend_from_slice(&scaled.to_le_bytes());
    }
    out
}

pub fn normalize_ru(text: &str) -> String {
    text.to_lowercase()
        .replace('ё', "е")
        .chars()
        .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn is_stop_phrase(text: &str) -> bool {
    let n = normalize_ru(text);
    STOP_WORDS.iter().any(|w| n == *w || n.starts_with(&format!("{w} ")))
}

pub fn is_quick_command(text: &str) -> bool {
    let n = normalize_ru(text);
    QUICK_WORDS.iter().any(|w| n == *w)
}

/// Normalize ASR text so split/phonetic variants of "окей атри" match reliably
/// (ported from takt-speaker/server/wakeword.py).
fn normalize_wake_phrase(text: &str) -> String {
    let mut s = text
        .to_lowercase()
        .replace('ё', "е")
        .replace("[unk]", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for (src, dst) in [
        ("о кей", "окей"),
        ("okay", "окей"),
        ("ok ", "окей "),
        ("ок ", "окей "),
        ("оке ", "окей "),
        ("atri", "атри"),
        ("отри", "атри"),
        ("атли", "атри"),
        ("отли", "атри"),
        ("атре", "атри"),
        ("арти", "атри"),
        ("адри", "атри"),
        ("одри", "атри"),
        ("атры", "атри"),
        ("этри", "атри"),
        ("астру", "астра"),
        ("астре", "астра"),
        ("астрой", "астра"),
        ("astra", "астра"),
        ("стэлла", "стелла"),
        ("стэла", "стелла"),
        ("стела", "стелла"),
        ("стелу", "стелла"),
        ("стеле", "стелла"),
        ("стеллу", "стелла"),
        ("стелле", "стелла"),
        ("стелой", "стелла"),
        ("стеллой", "стелла"),
        ("stella", "стелла"),
    ] {
        if s.contains(src) {
            s = s.replace(src, dst);
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn match_takt_wake(text: &str, cfg_wake: &str) -> Option<String> {
    let norm = normalize_wake_phrase(text);
    let target = normalize_wake_phrase(cfg_wake);
    if norm.is_empty() || target.is_empty() {
        return None;
    }
    let words: Vec<&str> = norm.split_whitespace().collect();
    let twords: Vec<&str> = target.split_whitespace().collect();
    if words.len() < twords.len() {
        return None;
    }
    for i in 0..=(words.len() - twords.len()) {
        if words[i..i + twords.len()] == twords[..] {
            return Some(words[i + twords.len()..].join(" "));
        }
    }
    None
}

pub fn match_wake(text: &str, custom_wake: &str) -> (bool, bool, String) {
    let n = normalize_ru(text);
    if n.is_empty() {
        return (false, false, String::new());
    }
    let cw = normalize_ru(custom_wake);
    if !cw.is_empty() && (n == cw || n.starts_with(&format!("{cw} "))) {
        let rest = n.strip_prefix(&cw).unwrap_or("").trim().to_string();
        return (true, true, rest);
    }
    for w in PRIMARY_WAKES {
        if n == *w || n.starts_with(&format!("{w} ")) {
            let rest = n.strip_prefix(w).unwrap_or("").trim().to_string();
            return (true, true, rest);
        }
    }
    for w in FUZZY_WAKES {
        if n == *w || n.starts_with(&format!("{w} ")) {
            let rest = n.strip_prefix(w).unwrap_or("").trim().to_string();
            return (true, false, rest);
        }
    }
    (false, false, String::new())
}

fn match_configured_wake(text: &str, custom_wake: &str) -> (bool, String) {
    let normalized = normalize_ru(&text.replace("[unk]", ""));
    let configured = normalize_ru(custom_wake);
    if normalized.is_empty() || configured.is_empty() {
        return (false, String::new());
    }
    let aliases: &[&str] = match configured.as_str() {
        "атри" => &["атри", "а три", "atri"],
        "алиса" => &["алиса", "alice"],
        _ => {
            return wake_rest(&normalized, &configured)
                .filter(|rest| !is_atrium_continuation(rest, &configured))
                .map(|rest| (true, rest.to_string()))
                .unwrap_or_else(|| (false, String::new()));
        }
    };
    for alias in aliases {
        if let Some(rest) = wake_rest(&normalized, alias) {
            if is_atrium_continuation(rest, &configured) {
                continue;
            }
            return (true, rest.to_string());
        }
    }
    (false, String::new())
}

fn wake_rest<'a>(normalized: &'a str, alias: &str) -> Option<&'a str> {
    if normalized == alias {
        return Some("");
    }
    normalized.strip_prefix(alias)?.strip_prefix(' ').map(str::trim)
}

fn is_atrium_continuation(rest: &str, configured: &str) -> bool {
    configured == "атри"
        && matches!(rest.split_whitespace().next(), Some("ум" | "юм"))
}

pub fn push_bounded_utterance(buf: &mut Vec<u8>, chunk: &[u8]) -> bool {
    let remaining = MAX_UTTERANCE_BYTES.saturating_sub(buf.len());
    if remaining == 0 {
        return true;
    }
    let take = chunk.len().min(remaining);
    buf.extend_from_slice(&chunk[..take]);
    buf.len() >= MAX_UTTERANCE_BYTES
}

fn is_music_playing_now() -> bool {
    if std::fs::read_to_string("/run/atrios/ymusic-playing")
        .map(|s| s.trim() == "1")
        .unwrap_or(false)
    {
        return true;
    }
    std::fs::read_to_string("/run/atrios/ymusic_status.json")
        .map(|s| s.contains("\"state\": \"playing\"") || s.contains("\"state\":\"playing\""))
        .unwrap_or(false)
}

fn set_speaker_volume_async(pct: i32) {
    let clamped = pct.clamp(5, 100).to_string();
    let _ = Command::new("/usr/lib/atrios/audio")
        .args(["volume", &clamped])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

const YMUSIC_DUCK_FLAG: &str = "/var/run/atrios/ymusic_duck";

fn set_music_dsp_duck(on: bool) {
    if on {
        let _ = std::fs::create_dir_all("/var/run/atrios");
        let _ = std::fs::write(YMUSIC_DUCK_FLAG, b"1");
    } else {
        let _ = std::fs::remove_file(YMUSIC_DUCK_FLAG);
    }
}

fn duck_music_volume() -> Option<i32> {
    if !is_music_playing_now() {
        return None;
    }
    set_music_dsp_duck(true);
    let cur = std::fs::read_to_string("/var/lib/atrios/volume")
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(50)
        .clamp(5, 100);
    let ducked = (cur / 2 - 5).clamp(5, cur);
    if ducked < cur {
        set_speaker_volume_async(ducked);
        info!(cur, ducked, "ducked music volume (DSP + hw) for assistant turn");
        Some(cur)
    } else {
        Some(cur)
    }
}

fn parse_realtime_mode_json(raw: &str) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return false;
    };
    let plugins = v.get("plugins");
    let persona = plugins.and_then(|p| p.get("atri-persona").or_else(|| p.get("ovos-persona")));
    let listener = plugins.and_then(|p| p.get("atri-listener"));
    if listener.and_then(|l| l.get("realtime_mode")).and_then(|x| x.as_bool()).unwrap_or(false) {
        return true;
    }
    if persona.and_then(|l| l.get("realtime_mode")).and_then(|x| x.as_bool()).unwrap_or(false) {
        return true;
    }
    persona
        .and_then(|l| l.get("provider"))
        .and_then(|x| x.as_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("gemini_live"))
}

fn is_realtime_mode_enabled() -> bool {
    std::fs::read_to_string("/var/lib/atrios/atri/plugin-settings.json")
        .map(|s| parse_realtime_mode_json(&s))
        .unwrap_or(false)
}

fn spawn_reaped(program: &str, args: &[&str]) {
    let prog = program.to_string();
    let argv: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
    std::thread::spawn(move || {
        if let Ok(mut child) = Command::new(&prog)
            .args(&argv)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            let _ = child.wait();
        }
    });
}

fn trigger_light(args: &[&str]) {
    let _ = std::fs::create_dir_all("/var/run/atrios");
    if args.first() == Some(&"ring") {
        let _ = Command::new("/usr/bin/pkill")
            .args(["-f", "light ring"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if args.get(1) == Some(&"off") {
            let _ = Command::new("/usr/lib/atrios/light")
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            return;
        }
    } else if args.first() == Some(&"screen") {
        let _ = Command::new("/usr/bin/pkill")
            .args(["-f", "light screen"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if args.get(1) == Some(&"clock") {
            let _ = std::fs::write("/var/run/atrios/screen_mode", "clock
");
            let _ = Command::new("/usr/lib/atrios/light")
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            return;
        } else if args.get(1) == Some(&"eyes") {
            let _ = std::fs::write("/var/run/atrios/screen_mode", "ai
");
        }
    }
    if args.first() == Some(&"ring") {
        // Ensure previous ring animation terminates before starting a new one (prevents layering).
        let _ = Command::new("/usr/bin/pkill")
            .args(["-f", "/usr/lib/atrios/light ring"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    spawn_reaped("/usr/lib/atrios/light", args);
}
fn music_active() -> bool {
    if std::fs::read_to_string("/var/run/atrios/ymusic-playing")
        .map(|s| s.trim() == "1")
        .unwrap_or(false)
    {
        return true;
    }
    if let Ok(txt) = std::fs::read_to_string("/var/run/atrios/ymusic_status.json") {
        if txt.contains(r#""state": "playing""#) || txt.contains(r#""state": "loading""#) {
            return true;
        }
    }
    false
}

struct ListenerPlugin {
    tts_speaking: Arc<AtomicBool>,
    stop_requested: Arc<AtomicBool>,
    followup_requested: Arc<AtomicBool>,
    stop_epoch_ms: Arc<std::sync::atomic::AtomicU64>,
    tts_ended_epoch_ms: Arc<std::sync::atomic::AtomicU64>,
}

impl AtriPlugin for ListenerPlugin {
    fn id(&self) -> &'static str {
        "atri-listener"
    }

    fn handle(&mut self, message: &AtriMessage) -> Vec<AtriMessage> {
        match message.message_type.as_str() {
            MSG_AUDIO_OUTPUT_START => {
                self.followup_requested.store(false, Ordering::SeqCst);
                self.tts_speaking.store(true, Ordering::SeqCst);
            }
            MSG_AUDIO_OUTPUT_END => {
                self.tts_speaking.store(false, Ordering::SeqCst);
                let stopped = message
                    .data
                    .get("stopped")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                self.tts_ended_epoch_ms.store(now_ms, Ordering::SeqCst);
                let last_stop = self.stop_epoch_ms.load(Ordering::SeqCst);
                let no_followup = message
                    .data
                    .get("no_followup")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let recently_stopped = last_stop > 0 && now_ms.saturating_sub(last_stop) < 3000;
                if !stopped && !recently_stopped && !no_followup {
                    self.followup_requested.store(true, Ordering::SeqCst);
                } else {
                    self.followup_requested.store(false, Ordering::SeqCst);
                }
            }
            MSG_STOP => {
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                self.stop_epoch_ms.store(now_ms, Ordering::SeqCst);
                self.followup_requested.store(false, Ordering::SeqCst);
                self.stop_requested.store(true, Ordering::SeqCst);
                self.tts_speaking.store(false, Ordering::SeqCst);
            }
            _ => {}
        }
        Vec::new()
    }
}

fn spawn_audio_loop(
    sender: BusSender,
    tts_speaking: Arc<AtomicBool>,
    stop_requested: Arc<AtomicBool>,
    followup_requested: Arc<AtomicBool>,
    tts_ended_epoch_ms: Arc<std::sync::atomic::AtomicU64>,
) {
    std::thread::spawn(move || {
        let startup_settings = load_plugin_settings("atri-listener");
        let startup_diagnostic_only = startup_settings
            .get("wake_diagnostic_only")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let mut voiceprints = VoiceprintStore::load();
        let mut pending_name_enroll_until: Option<Instant> = None;
        let mut vosk = if startup_diagnostic_only {
            info!("wake diagnostic mode: Vosk STT is not loaded");
            None
        } else {
            match VoskEngine::load() {
                Ok(v) => {
                    info!("atri-listener: loaded Vosk model for post-wake STT");
                    Some(v)
                }
                Err(e) => {
                    warn!(%e, "Vosk STT unavailable; OEM wake spotter remains independent");
                    let _ = sender.emit(AtriMessage::plugin_error("atri-listener", e));
                    None
                }
            }
        };

        loop {
            let settings = load_plugin_settings("atri-listener");
            let custom_wake = settings
                .get("wake_word")
                .and_then(|v| v.as_str())
                .unwrap_or("окей атри")
                .to_string();
            let whisper_enabled = settings
                .get("whisper_enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let station_spotter_enabled = settings
                .get("station_command_spotter_enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let wake_diagnostic_only = settings
                .get("wake_diagnostic_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            let norm_cfg_wake = normalize_wake_phrase(&custom_wake);
            let use_vosk_takt_wake = matches!(norm_cfg_wake.as_str(), "атри" | "окей атри");
            let wake_model_dir = if use_vosk_takt_wake {
                info!(wake = %norm_cfg_wake, "wake engine: open-vocab Vosk (takt-speaker mode)");
                None
            } else {
                wake_spotter_model_dir(&custom_wake)
            };
            let mut wake_spotter = if use_vosk_takt_wake {
                None
            } else {
                match wake_model_dir {
                Some(model_dir)
                    if std::path::Path::new(model_dir).is_dir()
                        || (model_dir == STATION_ATRI_WAKE_MODEL_DIR
                            && std::path::Path::new(OWW_SPOTTER_BIN).is_file()
                            && std::path::Path::new(OWW_ATRI_MODEL_FILE).is_file()) => {
                    match StationCommandSpotter::spawn_with_model(model_dir) {
                        Ok(s) => Some(s),
                        Err(e) => {
                            warn!(%e, "OEM wake spotter failed to start; Vosk is not used as wake fallback");
                            let _ = sender.emit(AtriMessage::plugin_error("atri-listener", e));
                            None
                        }
                    }
                }
                Some(model_dir) => {
                    let e = format!("OEM wake spotter model is missing: {model_dir}; no Vosk wake fallback is active");
                    warn!(%e);
                    let _ = sender.emit(AtriMessage::plugin_error("atri-listener", e));
                    None
                }
                None => {
                    let e = format!("no OEM wake spotter model is mapped for wake word {custom_wake}");
                    warn!(%e);
                    let _ = sender.emit(AtriMessage::plugin_error("atri-listener", e));
                    None
                }
                }
            };

            let mut command_spotter = if station_spotter_enabled {
                match StationCommandSpotter::spawn() {
                    Ok(s) => Some(s),
                    Err(e) => {
                        warn!(%e, "OEM command spotter unavailable; Vosk quick-command fallback remains active");
                        let _ = sender.emit(AtriMessage::plugin_error("atri-listener", e));
                        None
                    }
                }
            } else {
                None
            };

            let mut child = match Command::new("/usr/lib/atrios/atri-aec")
                .arg("--dual-vqe")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    error!("failed to spawn atri-aec --dual-vqe: {e}");
                    let _ = sender.emit(AtriMessage::plugin_error(
                        "atri-listener",
                        format!("atri-aec spawn failed: {e}"),
                    ));
                    std::thread::sleep(Duration::from_secs(3));
                    continue;
                }
            };
            let mut stdout = child.stdout.take().expect("piped stdout");
            info!("atri-listener: connected to atri-aec --dual-vqe (YNDX-0053 MAX)");

            let mut raw = vec![0u8; DUAL_FRAME_BYTES];
            let mut pre_roll: VecDeque<Vec<u8>> = VecDeque::with_capacity(PRE_ROLL_FRAMES);
            let mut utt: Vec<u8> = Vec::with_capacity(SR * 2 * 3);
            let mut noise_rms: f32 = 80.0;
            let mut speaking = false;
            let mut speech_hits: u32 = 0;
            let mut silence_frames: u32 = 0;
            let mut peak_rms: f32 = 0.0;
            let mut recent_rms_win: VecDeque<f32> = VecDeque::with_capacity(16);
                let mut wake_verify_ring: VecDeque<u8> = VecDeque::with_capacity(48000);
                let mut ducked_volume: Option<i32> = None;
                const WAKE_VERIFY_RING_BYTES: usize = 32000; // 1.00s @ 16kHz S16_LE
            let mut active_until: Option<Instant> = None;
            let mut thinking_until: Option<Instant> = None;
            let mut followup_guard_until: Option<Instant> = None;
            let mut suppress_followup_until: Option<Instant> = None;
            let mut last_tts_ended_at: Option<Instant> = None;
            let mut prev_tts_speaking = false;
            let mut active_stt_gain: f32 = 1.0;
            let mut last_live_text = String::new();
            let mut stable_text_frames: u32 = 0;
            let mut recent_station_command: Option<(String, Instant)> = None;
            let mut last_wake_hit_at: Option<Instant> = None;
            let mut wake_prev_norm = String::new();
            let mut wake_prev_at: Option<Instant> = None;
            let mut last_vosk_wake_at: Option<Instant> = None;
            let mut wake_pending_since: Option<Instant> = None;
            let mut wake_pending_word = String::new();
            let mut live_session: Option<LiveSession> = None;
            let mut last_speaker_name: Option<String> = None;
            let mut last_cmd_hit_at: Option<Instant> = None;
            let mut capture_ready_sent = false;
            let capture_started_at = Instant::now();
            let _ = std::fs::remove_file("/var/run/atrios/assistant_button");

            loop {
                let tts_now = tts_speaking.load(Ordering::Relaxed);
                if prev_tts_speaking && !tts_now {
                    thinking_until = None;
                    last_tts_ended_at = Some(Instant::now());
                }
                prev_tts_speaking = tts_now;
                if followup_requested.swap(false, Ordering::SeqCst)
                    && !tts_now
                    && !stop_requested.load(Ordering::Relaxed)
                    && !suppress_followup_until.is_some_and(|t| Instant::now() < t)
                    && !wake_diagnostic_only
                {
                    thinking_until = None;
                    speaking = false;
                    speech_hits = 0;
                    silence_frames = 0;
                    peak_rms = 0.0;
                    active_stt_gain = 1.0;
                    utt.clear();
                    pre_roll.clear();
                    if let Some(vosk_engine) = vosk.as_mut() {
                        vosk_engine.reset_full_stream();
                    }
                    followup_guard_until = Some(Instant::now() + Duration::from_millis(280));
                    active_until = Some(Instant::now() + Duration::from_secs(ACTIVE_WINDOW_SECS));
                    info!(secs = ACTIVE_WINDOW_SECS, "atri-listener: auto follow-up window opened");
                    let _ = sender.emit(AtriMessage::new(
                        MSG_RECORD_BEGIN,
                        json!({"mode": "followup", "spotter": "auto_followup"}),
                    ));
                    trigger_light(&["ring", "fill", "0", "210", "130"]);
                    if let Ok(sock) = std::net::UdpSocket::bind("127.0.0.1:0") {
                        let _ = sock.send_to(b"state:listening\n", "127.0.0.1:5055");
                    }
                    let _ = std::fs::write("/var/run/atrios/screen_mode", "ai\n");
                }
                if let Some(t) = thinking_until {
                    if Instant::now() >= t {
                        thinking_until = None;
                    }
                }

                if !tts_now && active_until.is_none() && thinking_until.is_none() && live_session.is_none() {
                    if let Some(orig) = ducked_volume.take() {
                        set_music_dsp_duck(false);
                        set_speaker_volume_async(orig);
                        info!(orig, "restored music volume after TTS/turn finished");
                    }
                }
                if std::path::Path::new("/var/run/atrios/assistant_button").exists() {
                    let _ = std::fs::remove_file("/var/run/atrios/assistant_button");
                    let is_assistant_active = tts_now
                        || active_until.is_some()
                        || thinking_until.is_some()
                        || live_session.is_some();
                    if is_assistant_active {
                        info!("atri-listener: hardware button -> cancel/stop assistant");
                        if let Some(ls) = live_session.take() {
                            ls.stop();
                        }
                        if let Some(orig) = ducked_volume.take() {
                            set_music_dsp_duck(false);
                        set_speaker_volume_async(orig);
                            info!(orig, "restored music volume on button cancel");
                        }
                        active_until = None;
                        thinking_until = None;
                        speaking = false;
                        speech_hits = 0;
                        silence_frames = 0;
                        peak_rms = 0.0;
                        utt.clear();
                        pre_roll.clear();
                        if let Some(vosk_engine) = vosk.as_mut() {
                            vosk_engine.reset_full_stream();
                            vosk_engine.reset_fast_stream();
                        }
                        let _ = sender.emit(AtriMessage::stop());
                        // Also pause active music when user says "стоп" without wake word
                        if std::fs::read_to_string("/run/atrios/ymusic-playing")
                            .map(|s| s.trim() == "1")
                            .unwrap_or(false)
                        {
                            let _ = Command::new("/usr/lib/atrios/ymusic")
                                .arg("pause")
                                .stdin(Stdio::null())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .spawn();
                            info!("OEM command spotter: stop -> paused active music");
                        }
                        trigger_light(&["ring", "off"]);
                        trigger_light(&["screen", "clock"]);
                    } else {
                        info!("atri-listener: hardware button -> summon assistant");
                        if ducked_volume.is_none() {
                            ducked_volume = duck_music_volume();
                        }
                        speaking = false;
                        speech_hits = 0;
                        silence_frames = 0;
                        peak_rms = 0.0;
                        active_stt_gain = 1.0;
                        utt.clear();
                        pre_roll.clear();
                        if let Some(vosk_engine) = vosk.as_mut() {
                            vosk_engine.reset_full_stream();
                        }
                        if is_realtime_mode_enabled() {
                            if let Some(ls) = live_session.take() {
                                ls.stop();
                            }
                            live_session = LiveSession::start("", false, last_speaker_name.clone(), Arc::clone(&tts_speaking), sender.clone(), trigger_light);
                            active_until = None;
                            info!("atri-listener: started Gemini Live session (button)");
                        } else {
                            active_until = Some(Instant::now() + Duration::from_secs(ACTIVE_WINDOW_SECS));
                        }
                        let _ = sender.emit(AtriMessage::new(
                            MSG_WAKEWORD,
                            json!({"wake_word": custom_wake, "whisper": false, "source": "button"}),
                        ));
                        let _ = sender.emit(AtriMessage::new(
                            MSG_RECORD_BEGIN,
                            json!({"mode": "active", "spotter": "hardware_button"}),
                        ));
                        trigger_light(&["ring", "fill", "0", "210", "130"]);
                        trigger_light(&["screen", "eyes", "listening"]);
                    }
                }
                if stop_requested.swap(false, Ordering::SeqCst) {
                    if let Some(ls) = live_session.take() {
                        ls.stop();
                    }
                    active_until = None;
                    thinking_until = None;
                    followup_guard_until = None;
                    suppress_followup_until = Some(Instant::now() + Duration::from_secs(2));
                    followup_requested.store(false, Ordering::SeqCst);
                    speaking = false;
                    speech_hits = 0;
                    silence_frames = 0;
                    utt.clear();
                    if let Some(vosk_engine) = vosk.as_mut() {
                        vosk_engine.reset_full_stream();
                    }
                    trigger_light(&["ring", "off"]);
                    trigger_light(&["screen", "clock"]);
                }
                if let Some(deadline) = active_until {
                    let now_i = Instant::now();
                    if (now_i >= deadline && !speaking) || now_i >= deadline + Duration::from_secs(2) {
                        active_until = None;
                        speaking = false;
                        speech_hits = 0;
                        silence_frames = 0;
                        utt.clear();
                        trigger_light(&["ring", "off"]);
                        trigger_light(&["screen", "clock"]);
                    }
                }
                if stdout.read_exact(&mut raw).is_err() {
                    warn!("atri-aec stream ended; restarting capture");
                    let _ = sender.emit(AtriMessage::plugin_status(
                        "atri-listener",
                        false,
                        "atri-aec audio stream ended",
                    ));
                    let _ = sender.emit(AtriMessage::plugin_error(
                        "atri-listener",
                        "atri-aec audio stream ended",
                    ));
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                if !capture_ready_sent {
                    let _ = sender.emit(AtriMessage::plugin_status("atri-listener", true, ""));
                    capture_ready_sent = true;
                }
                let is_tts = tts_speaking.load(Ordering::Relaxed);
                let is_music = music_active();
                let use_bnr = is_tts || is_music;
                // Quasar feeds clean `vqe` (ch 0) to spotter (spotterChannelName="vqe");
                // `vqe_bnr` (ch 1) in station-vqe-host can hard-clip to 32767.5 under loud music!
                let vqe_clean = deinterleave_dual_vqe(&raw, false);
                let mono = if is_tts { deinterleave_dual_vqe(&raw, true) } else { vqe_clean.clone() };
                let rms = frame_rms(&mono);
                if recent_rms_win.len() == 16 {
                    recent_rms_win.pop_front();
                }
                recent_rms_win.push_back(rms);

                let mut wake_hits = Vec::new();
                let mut wake_failure: Option<String> = None;
                if let Some(spotter) = wake_spotter.as_mut() {
                    let (lines, failed) = spotter.poll();
                    for line in lines {
                        if let Some(phrase) = line.strip_prefix("HIT ") {
                            wake_hits.push(phrase.to_string());
                        } else if line.starts_with("ERROR ") {
                            wake_failure = Some(line);
                        }
                    }
                    if failed && wake_failure.is_none() {
                        wake_failure = Some("OEM wake spotter host exited".into());
                    }
                    if wake_failure.is_none() {
                        // Match Quasar `spotterChannelName: "vqe"` (ch 0) during music to avoid
                        // vqe_bnr 32767.5 clipping bursts; keep BNR during TTS barge-in.
                        let wake_pcm = if is_tts { &mono } else { &vqe_clean };
                        wake_verify_ring.extend(wake_pcm.iter().copied());
                        while wake_verify_ring.len() > WAKE_VERIFY_RING_BYTES {
                            wake_verify_ring.pop_front();
                        }
                        if let Err(e) = spotter.feed(wake_pcm) {
                            wake_failure = Some(e);
                        }
                    }
                }
                if let Some(e) = wake_failure {
                    warn!(%e, "disabling OEM wake spotter; Vosk wake fallback is disabled");
                    let _ = sender.emit(AtriMessage::plugin_error(
                        "atri-listener",
                        format!("OEM wake spotter disabled: {e}"),
                    ));
                    wake_spotter = None;
                }
                let in_boot_warmup = capture_started_at.elapsed() < Duration::from_secs(3);
                for phrase in wake_hits {
                    if in_boot_warmup {
                        info!(%phrase, "ignoring wake hit during 3s startup warmup");
                        continue;
                    }
                    if last_wake_hit_at.is_some_and(|t| t.elapsed() < Duration::from_millis(1200)) {
                        info!(%phrase, "ignoring duplicate wake hit within 1200ms debounce");
                        continue;
                    }
                    let mut sorted_rms: Vec<f32> = recent_rms_win.iter().copied().collect();
                    sorted_rms.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
                    let recent_peak_rms = sorted_rms.first().copied().unwrap_or(rms);
                    // 4th-highest frame out of 16 (~128ms sustained vocal energy) rejects single-frame
                    // kick-drum / snare / bass transients during music while passing real speech.
                    // Use 2nd-highest frame (~64ms) so the silent 'т' closure in "Ат-ри"
                    // never drops real fast normal-voice wakes while still rejecting 1-frame clicks.
                    let sustained_rms = sorted_rms
                        .get(1)
                        .copied()
                        .unwrap_or(recent_peak_rms);
                    let check_rms = sustained_rms;
                    let wake_snr_floor = if use_bnr && !is_tts {
                        (noise_rms * 1.35).max(120.0)
                    } else if whisper_enabled {
                        (noise_rms * 1.32).max(85.0)
                    } else {
                        (noise_rms * 1.40).max(100.0)
                    };
                    if is_tts {
                        // Zero self-interruption: never wake on own TTS playback/echo.
                        // Intentional barge-in uses "стоп" (command spotter) or hardware button.
                        info!(
                            %phrase,
                            sustained_rms,
                            recent_peak_rms,
                            noise_rms,
                            "ignoring wake hit during active TTS playback (anti-self-interrupt)"
                        );
                        continue;
                    }
                    let now_ms_w = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    let last_end_ms = tts_ended_epoch_ms.load(Ordering::SeqCst);
                    let in_atomic_tail = last_end_ms > 0 && now_ms_w.saturating_sub(last_end_ms) < 550;
                    if in_atomic_tail || last_tts_ended_at.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
                        info!(
                            %phrase,
                            sustained_rms,
                            "ignoring trailing TTS echo wake hit within 550ms cooldown"
                        );
                        continue;
                    }
                    if check_rms < wake_snr_floor || (is_music && sustained_rms > 24000.0) {
                        info!(
                            %phrase,
                            sustained_rms,
                            recent_peak_rms,
                            noise_rms,
                            wake_snr_floor,
                            use_bnr,
                            "ignoring low-SNR or clipped background/music wake hit"
                        );
                        continue;
                    }
                    last_wake_hit_at = Some(Instant::now());
                    let phrase = normalize_ru(&phrase);
                    let requested = normalize_ru(&custom_wake);
                    if phrase.is_empty() || phrase != requested {
                        warn!(%phrase, %requested, "ignored OEM wake event that does not match the configured wake word");
                        continue;
                    }
                    let music_active = use_bnr || is_music_playing_now();
                    if requested == "атри" && active_until.is_none() && !is_tts && use_bnr {
                        // Music playing: balanced floor so clear foreground "Атри!" wakes reliably
                        let music_wake_floor = (noise_rms * 1.25).max(160.0);
                        if sustained_rms < music_wake_floor {
                            info!(sustained_rms, noise_rms, music_wake_floor, "ignored low-SNR wake hit during music playback");
                            continue;
                        }
                    }
                    // Strong foreground voice skips flaky Stage-3 Vosk OOV check so real "Атри!"
                    // never gets dropped as "смотри"/"натри" — including during music playback.
                    let strong_fg_wake = if music_active {
                        sustained_rms >= (noise_rms * 3.0).max(320.0)
                    } else {
                        sustained_rms >= (noise_rms * 5.0).max(600.0)
                    };
                    if requested == "атри" && active_until.is_none() && !is_tts && !strong_fg_wake && wake_verify_ring.len() >= 16000 {
                        if let Some(vosk_engine) = vosk.as_mut() {
                            let ring_bytes: Vec<u8> = wake_verify_ring.iter().copied().collect();
                            let vosk_text = vosk_engine.verify_wake_open_vocab(&ring_bytes);
                            let mut allowed = wake_vosk_allows_atri(&vosk_text);
                            // Reject empty/unrecognized Vosk output on room sounds or weak leakage.
                            // During music, neural OWW hit above 2x noise floor is accepted even when
                            // music bed masks Vosk open-vocab decoding.
                            if allowed && vosk_text.is_empty() {
                                if music_active {
                                    allowed = sustained_rms >= (noise_rms * 2.0).max(200.0);
                                } else if !whisper_enabled || sustained_rms < (noise_rms * 2.4).max(200.0) {
                                    allowed = false;
                                }
                            }
                            info!(%vosk_text, allowed, sustained_rms, noise_rms, use_bnr, "Stage-3 Vosk open-vocab wake verification");
                            if !allowed {
                                continue;
                            }
                        }
                    }
                    info!(%phrase, sustained_rms, recent_peak_rms, noise_rms, use_bnr, "OEM station wake spotter hit");
                    if ducked_volume.is_none() && (use_bnr || is_music_playing_now()) {
                        ducked_volume = duck_music_volume();
                    }
                    if wake_diagnostic_only {
                        trigger_light(&["ring", "green", "2"]);
                        trigger_light(&["screen", "heard", "OK", "2"]);
                        continue;
                    }
                    let interrupted_tts = is_tts;
                    if interrupted_tts {
                        let _ = sender.emit(AtriMessage::stop());
                    }
                    if active_until.is_none() || interrupted_tts {
                        // Reset any in-progress wake-word audio so the wake word never bleeds
                        // into post-wake STT or triggers premature VAD cutoff on a pause.
                        speaking = false;
                        speech_hits = 0;
                        silence_frames = 0;
                        peak_rms = 0.0;
                        active_stt_gain = 1.0;
                        thinking_until = None;
                        utt.clear();
                        pre_roll.clear();
                        if let Some(vosk_engine) = vosk.as_mut() {
                            vosk_engine.reset_full_stream();
                        }
                        active_until = Some(Instant::now() + Duration::from_secs(ACTIVE_WINDOW_SECS));
                        let _ = sender.emit(AtriMessage::new(
                            MSG_WAKEWORD,
                            json!({"wake_word": custom_wake, "whisper": !use_bnr && rms < 1100.0}),
                        ));
                        let _ = sender.emit(AtriMessage::new(
                            MSG_RECORD_BEGIN,
                            json!({"mode": "active", "spotter": "station_oem"}),
                        ));
                        trigger_light(&["ring", "fill", "0", "210", "130"]);
                        trigger_light(&["screen", "eyes", "listening"]);
                    }
                }

                if use_vosk_takt_wake && active_until.is_none() && live_session.is_none() {
                    let in_tts_tail = is_tts
                        || last_tts_ended_at.is_some_and(|t| t.elapsed() < Duration::from_millis(550));
                    let in_cooldown = last_vosk_wake_at
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(2000));
                    if !in_boot_warmup && !in_tts_tail && !in_cooldown {
                        if let Some(vosk_engine) = vosk.as_mut() {
                            let (endpointed, raw_live) = vosk_engine.feed_full_stream(&vqe_clean);
                            let norm = normalize_wake_phrase(&raw_live);
                            if !norm.is_empty() {
                                let candidates: &[&str] = &[norm_cfg_wake.as_str()];
                                let mut matched: Option<(&str, String)> = None;
                                for &cand in candidates {
                                    if let Some(rest) = match_takt_wake(&norm, cand) {
                                        matched = Some((cand, rest));
                                        break;
                                    }
                                }
                                if matched.is_none()
                                    && !wake_prev_norm.is_empty()
                                    && wake_prev_at.is_some_and(|t| t.elapsed() <= Duration::from_millis(2200))
                                {
                                    let stitched = normalize_wake_phrase(&format!("{wake_prev_norm} {norm}"));
                                    for &cand in candidates {
                                        if let Some(rest) = match_takt_wake(&stitched, cand) {
                                            matched = Some((cand, rest));
                                            break;
                                        }
                                    }
                                }
                                let confirmed_wake = if let Some((hit_wake, trailing)) = matched {
                                    if endpointed {
                                        wake_pending_since = None;
                                        wake_pending_word.clear();
                                        Some((hit_wake, trailing))
                                    } else {
                                        if wake_pending_word != hit_wake || wake_pending_since.is_none() {
                                            wake_pending_word = hit_wake.to_string();
                                            wake_pending_since = Some(Instant::now());
                                        }
                                        let waited = wake_pending_since
                                            .map(|t| t.elapsed() >= Duration::from_millis(320))
                                            .unwrap_or(false);
                                        if waited {
                                            wake_pending_since = None;
                                            wake_pending_word.clear();
                                            Some((hit_wake, trailing))
                                        } else {
                                            None
                                        }
                                    }
                                } else {
                                    if wake_pending_since.is_some() {
                                        info!(%raw_live, %norm, "Vosk partial wake cancelled (word extended)");
                                        wake_pending_since = None;
                                        wake_pending_word.clear();
                                    }
                                    None
                                };
                                if let Some((hit_wake, trailing)) = confirmed_wake {
                                    last_vosk_wake_at = Some(Instant::now());
                                    wake_prev_norm.clear();
                                    wake_prev_at = None;
                                    let wake_rms = recent_rms_win.iter().copied().fold(rms, f32::max);
                                    let is_wh = !use_bnr && wake_rms < 260.0;
                                    info!(%hit_wake, %raw_live, %norm, %trailing, wake_rms, is_wh, "Vosk open-vocab wake hit (takt-speaker)");
                                    if ducked_volume.is_none() && (use_bnr || is_music_playing_now()) {
                                        ducked_volume = duck_music_volume();
                                    }
                                    speaking = false;
                                    speech_hits = 0;
                                    silence_frames = 0;
                                    peak_rms = 0.0;
                                    active_stt_gain = 1.0;
                                    thinking_until = None;
                                    utt.clear();
                                    pre_roll.clear();
                                    vosk_engine.reset_full_stream();
                                    let direct_local = !trailing.is_empty() && gemini_live::is_direct_local_command(&trailing);
                                    if direct_local && gemini_live::is_instant_music_pause(&trailing) {
                                        info!(%hit_wake, %trailing, "atri-listener: instant music/radio pause (direct)");
                                        gemini_live::pause_all_music_now();
                                        if let Some(orig) = ducked_volume.take() {
                                            set_music_dsp_duck(false);
                                            set_speaker_volume_async(orig);
                                        }
                                        active_until = None;
                                        thinking_until = None;
                                        trigger_light(&["ring", "off"]);
                                        trigger_light(&["screen", "clock"]);
                                    } else if direct_local && gemini_live::is_emotion_showcase_text(&trailing) {
                                        info!(%hit_wake, %trailing, "atri-listener: emotion showcase (direct)");
                                        gemini_live::spawn_emotion_showcase(
                                            Arc::clone(&stop_requested),
                                            Arc::new(AtomicBool::new(false)),
                                            trigger_light,
                                            false,
                                        );
                                        active_until = None;
                                    } else {
                                        let start_live = is_realtime_mode_enabled() && !direct_local;
                                        let _ = sender.emit(AtriMessage::new(
                                            MSG_WAKEWORD,
                                            json!({"wake_word": hit_wake, "whisper": is_wh}),
                                        ));
                                        let _ = sender.emit(AtriMessage::new(
                                            MSG_RECORD_BEGIN,
                                            json!({"mode": "active", "spotter": if start_live { "gemini_live" } else { "vosk_open_vocab" }}),
                                        ));
                                        trigger_light(&["ring", "fill", "0", "210", "130"]);
                                        trigger_light(&["screen", "eyes", "listening"]);
                                        if start_live {
                                            if let Some(ls) = live_session.take() {
                                                ls.stop();
                                            }
                                            live_session = LiveSession::start(&trailing, is_wh, last_speaker_name.clone(), Arc::clone(&tts_speaking), sender.clone(), trigger_light);
                                            active_until = None;
                                            info!(%hit_wake, %trailing, "atri-listener: started Gemini Live session");
                                        } else if direct_local {
                                            active_until = None;
                                        } else {
                                            active_until = Some(Instant::now() + Duration::from_secs(ACTIVE_WINDOW_SECS));
                                        }
                                        if !start_live && !trailing.is_empty() {
                                            let _ = sender.emit(AtriMessage::new(MSG_UTTERANCE, json!({
                                                "utterances": [trailing],
                                                "lang": "ru-ru",
                                                "quick_command": false,
                                                "whisper": is_wh,
                                                "spotter": "vosk_open_vocab"
                                            })));
                                        }
                                    }
                                } else if endpointed {
                                    wake_pending_since = None;
                                    wake_pending_word.clear();
                                    info!(%raw_live, %norm, "Vosk idle heard (no wake match)");
                                    if norm.split_whitespace().count() <= 3 {
                                        wake_prev_norm = norm;
                                        wake_prev_at = Some(Instant::now());
                                    } else {
                                        wake_prev_norm.clear();
                                        wake_prev_at = None;
                                    }
                                    vosk_engine.reset_full_stream();
                                }
                            } else if endpointed {
                                vosk_engine.reset_full_stream();
                            }
                        }
                    }
                }

                let mut station_failure: Option<String> = None;
                let mut station_hits = Vec::new();
                if let Some(spotter) = command_spotter.as_mut() {
                    let (lines, failed) = spotter.poll();
                    for line in lines {
                        if let Some(phrase) = line.strip_prefix("HIT ") {
                            station_hits.push(phrase.to_string());
                        } else if line.starts_with("ERROR ") {
                            station_failure = Some(line);
                        }
                    }
                    if failed && station_failure.is_none() {
                        station_failure = Some("station spotter host exited".into());
                    }
                    if station_failure.is_none() {
                        if let Err(e) = spotter.feed(&mono) {
                            station_failure = Some(e);
                        }
                    }
                }
                if let Some(e) = station_failure {
                    warn!(%e, "disabling OEM command spotter; Vosk fallback remains active");
                    let _ = sender.emit(AtriMessage::plugin_error(
                        "atri-listener",
                        format!("OEM command spotter disabled: {e}"),
                    ));
                    command_spotter = None;
                }

                let mut immediate_stop = false;
                for phrase in station_hits {
                    if in_boot_warmup {
                        info!(%phrase, "ignoring command spotter hit during 3s startup warmup");
                        continue;
                    }
                    let Some(command) = canonical_fast_command(&phrase) else { continue };
                    // Keep playback leakage from executing ordinary shortcuts. Stop remains
                    // available as the intentional immediate barge-in command.
                    if is_tts && command != "стоп" {
                        continue;
                    }
                    let debounce_ms = if command == "стоп" { 450 } else { 700 };
                    if last_cmd_hit_at.is_some_and(|t| t.elapsed() < Duration::from_millis(debounce_ms)) {
                        info!(%phrase, command, "ignoring duplicate command spotter hit within debounce");
                        continue;
                    }
                    if !is_tts {
                        let recent_peak_rms = recent_rms_win
                            .iter()
                            .copied()
                            .fold(rms, f32::max);
                        let cmd_snr_floor = if command == "стоп" {
                            (noise_rms * 1.05).max(32.0)
                        } else if use_bnr {
                            (noise_rms * 1.22).max(60.0)
                        } else {
                            (noise_rms * 1.30).max(55.0)
                        };
                        if recent_peak_rms < cmd_snr_floor {
                            info!(
                                %phrase,
                                command,
                                recent_peak_rms,
                                noise_rms,
                                cmd_snr_floor,
                                use_bnr,
                                "ignoring low-SNR background/music command spotter hit"
                            );
                            continue;
                        }
                    }
                    last_cmd_hit_at = Some(Instant::now());
                    if command == "стоп" {
                        info!(%phrase, "OEM command spotter: immediate stop");
                        let was_live = live_session.is_some();
                        if let Some(ls) = live_session.take() {
                            ls.stop();
                        }
                        let was_thinking = thinking_until.is_some();
                        let was_active = active_until.is_some() || was_live;
                        active_until = None;
                        thinking_until = None;
                        followup_guard_until = None;
                        suppress_followup_until = Some(Instant::now() + Duration::from_secs(2));
                        followup_requested.store(false, Ordering::SeqCst);
                        speaking = false;
                        speech_hits = 0;
                        silence_frames = 0;
                        last_live_text.clear();
                        stable_text_frames = 0;
                        utt.clear();
                        pre_roll.clear();
                        if let Some(vosk_engine) = vosk.as_mut() {
                            vosk_engine.reset_full_stream();
                        }
                        if let Some(orig) = ducked_volume.take() {
                            set_music_dsp_duck(false);
                        set_speaker_volume_async(orig);
                        }
                        let music_now = is_music_playing_now();
                        let stop_target = voice_stop_target(
                            true,
                            was_thinking || was_live,
                            is_tts,
                            was_active,
                            false,
                            false,
                            true,
                            true,
                            music_now,
                        );
                        let _ = sender.emit(AtriMessage::stop());
                        if music_now && matches!(stop_target, VoiceStopTarget::Music) {
                            let _ = Command::new("/usr/lib/atrios/ymusic")
                                .arg("pause")
                                .stdin(Stdio::null())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .spawn();
                            info!("OEM command spotter: stop -> paused active music");
                        }
                        trigger_light(&["ring", "off"]);
                        trigger_light(&["screen", "clock"]);
                        immediate_stop = true;
                        break;
                    }
                    if wake_diagnostic_only {
                        continue;
                    }
                    info!(%phrase, command, "OEM command spotter: local quick command");
                    recent_station_command = Some((command.to_string(), Instant::now()));
                    let _ = sender.emit(AtriMessage::new(
                        MSG_UTTERANCE,
                        json!({
                            "utterances": [command],
                            "lang": "ru-ru",
                            "quick_command": true,
                            "spotter": "station_oem",
                        }),
                    ));
                }
                if immediate_stop {
                    continue;
                }
                if let Some(ls) = live_session.as_mut() {
                    if ls.done.load(Ordering::SeqCst) {
                        if let Some(old_ls) = live_session.take() {
                            old_ls.stop();
                        }
                        if let Some(orig) = ducked_volume.take() {
                            set_music_dsp_duck(false);
                            set_speaker_volume_async(orig);
                        }
                        tts_speaking.store(false, Ordering::SeqCst);
                        trigger_light(&["ring", "off"]);
                        trigger_light(&["screen", "clock"]);
                        info!("atri-listener: Gemini Live session ended");
                    } else {
                        let feed_pcm = if ls.speaking.load(Ordering::SeqCst) { &mono } else { &vqe_clean };
                        ls.feed(feed_pcm);
                    }
                    continue;
                }
                if let Some(g) = followup_guard_until {
                    if Instant::now() < g {
                        continue;
                    }
                    followup_guard_until = None;
                }

                let is_active = active_until.is_some();
                let start_thr = if is_active {
                    if use_bnr {
                        (noise_rms * 1.45).max(95.0)
                    } else {
                        (noise_rms * 1.18).max(40.0)
                    }
                } else if use_bnr {
                    (noise_rms * 2.6).max(260.0)
                } else if whisper_enabled {
                    (noise_rms * 1.85).max(115.0)
                } else {
                    (noise_rms * 2.3).max(200.0)
                };
                // keep_thr MUST stay above noise_rms, otherwise ambient room noise keeps
                // `speaking = true` until the 10s hard utterance cap!
                let keep_thr = if is_active {
                    if use_bnr {
                        (noise_rms * 1.18).max(start_thr * 0.75).max(55.0)
                    } else {
                        (noise_rms * 1.08).max(start_thr * 0.72).max(32.0)
                    }
                } else {
                    (noise_rms * 1.35).max(start_thr * 0.65).max(75.0)
                };
                let needed_hits: u32 = if is_active { 1 } else { 2 };

                if !speaking {
                    if rms >= start_thr {
                        speech_hits += 1;
                        if speech_hits >= needed_hits {
                            speaking = true;
                            silence_frames = 0;
                            peak_rms = rms;
                            utt.clear();
                            if is_active {
                                let target_gain = (3800.0 / rms.max(85.0)).clamp(1.0, 18.0);
                                active_stt_gain = target_gain;
                            }
                            for pr in &pre_roll {
                                push_bounded_utterance(&mut utt, pr);
                            }
                            push_bounded_utterance(&mut utt, &mono);
                            if !wake_diagnostic_only {
                                if let Some(vosk_engine) = vosk.as_mut() {
                                    if is_active {
                                        last_live_text.clear();
                                        stable_text_frames = 0;
                                        vosk_engine.reset_full_stream();
                                        for pr in &pre_roll {
                                            let scaled = scale_pcm_gain(pr, active_stt_gain);
                                            let _ = vosk_engine.feed_full_stream(&scaled);
                                        }
                                        let scaled = scale_pcm_gain(&mono, active_stt_gain);
                                        let (_, live) = vosk_engine.feed_full_stream(&scaled);
                                        last_live_text = live;
                                    } else if command_spotter.is_none() {
                                        vosk_engine.reset_fast_stream();
                                        for pr in &pre_roll {
                                            let _ = vosk_engine.feed_fast_stream(pr);
                                        }
                                        let _ = vosk_engine.feed_fast_stream(&mono);
                                    }
                                }
                            }
                        }
                    } else {
                        speech_hits = 0;
                        noise_rms = noise_rms * 0.96 + rms * 0.04;
                        if pre_roll.len() == PRE_ROLL_FRAMES {
                            pre_roll.pop_front();
                        }
                        pre_roll.push_back(mono);
                    }
                    continue;
                }

                if rms > peak_rms {
                    peak_rms = rms;
                }
                if is_active && rms >= keep_thr {
                    let target_gain = (3500.0 / rms.max(120.0)).clamp(1.0, 12.0);
                    active_stt_gain = if target_gain < active_stt_gain {
                        active_stt_gain * 0.65 + target_gain * 0.35
                    } else {
                        active_stt_gain * 0.92 + target_gain * 0.08
                    };
                }
                let hit_max = push_bounded_utterance(&mut utt, &mono);
                let mut vosk_done = false;
                if !wake_diagnostic_only {
                    if let Some(vosk_engine) = vosk.as_mut() {
                        if is_active {
                            let scaled = scale_pcm_gain(&mono, active_stt_gain);
                            let (endpointed, live) = vosk_engine.feed_full_stream(&scaled);
                            let live_trimmed = live.trim();
                            let (live_wake, live_rest) = match_configured_wake(live_trimmed, &custom_wake);
                            let live_stop_cand = if live_wake { live_rest.as_str() } else { live_trimmed };
                            if !live_stop_cand.is_empty() && is_stop_phrase(live_stop_cand) {
                                info!(%live_trimmed, "atri-listener: absolute instant stop on partial stream");
                                speaking = false;
                                speech_hits = 0;
                                silence_frames = 0;
                                peak_rms = 0.0;
                                active_stt_gain = 1.0;
                                active_until = None;
                                thinking_until = None;
                                followup_guard_until = None;
                                suppress_followup_until = Some(Instant::now() + Duration::from_secs(2));
                                followup_requested.store(false, Ordering::SeqCst);
                                last_live_text.clear();
                                stable_text_frames = 0;
                                utt.clear();
                                pre_roll.clear();
                                vosk_engine.reset_full_stream();
                                if let Some(orig) = ducked_volume.take() {
                                    set_music_dsp_duck(false);
                        set_speaker_volume_async(orig);
                                }
                                let _ = sender.emit(AtriMessage::stop());
                                trigger_light(&["ring", "off"]);
                                trigger_light(&["screen", "clock"]);
                                continue;
                            }
                            if endpointed {
                                vosk_done = true;
                            } else if !live_trimmed.is_empty() {
                                if live_trimmed == last_live_text.as_str() {
                                    stable_text_frames += 1;
                                    // 18 frames (~576 ms) with no new words -> user finished speaking!
                                    if stable_text_frames >= 18 {
                                        vosk_done = true;
                                    }
                                } else {
                                    last_live_text = live_trimmed.to_string();
                                    stable_text_frames = 0;
                                }
                            } else {
                                stable_text_frames = 0;
                            }
                        } else if command_spotter.is_none() {
                            let _ = vosk_engine.feed_fast_stream(&mono);
                        }
                    }
                }
                let dyn_keep_thr = if is_active {
                    keep_thr.max((peak_rms * 0.18).min(noise_rms * 1.85))
                } else {
                    keep_thr
                };
                if rms < dyn_keep_thr {
                    silence_frames += 1;
                } else {
                    silence_frames = 0;
                }

                let end_frames = if is_active { 16 } else { 11 };
                if !hit_max && !vosk_done && silence_frames < end_frames {
                    continue;
                }

                speaking = false;
                if wake_diagnostic_only {
                    utt.clear();
                    continue;
                }
                let dur_ms = (utt.len() * 1000) / (SR * 2);
                if dur_ms < 320 {
                    utt.clear();
                    if is_active {
                        if let Some(vosk_engine) = vosk.as_mut() {
                            vosk_engine.reset_full_stream();
                        }
                    }
                    continue;
                }

                // When idle and OEM command spotter is active, skip burning CPU on idle Vosk STT.
                if !is_active && command_spotter.is_some() {
                    utt.clear();
                    continue;
                }

                let Some(vosk_engine) = vosk.as_mut() else {
                    utt.clear();
                    continue;
                };
                let mut quiet_speech = atri_plugin_sdk::voice_dsp::QuietSpeech::new();
                quiet_speech.observe_bytes(&utt, noise_rms);
                let is_whisper = !use_bnr && (peak_rms < 520.0 || quiet_speech.detected());
                let t0 = Instant::now();
                let (mut text, mut _confidence) = if is_active {
                    if let Some((stream_text, stream_conf)) = vosk_engine
                        .finish_full_stream()
                        .filter(|(t, _)| !t.trim().is_empty())
                    {
                        (stream_text, stream_conf)
                    } else {
                        let boosted = boost_whisper_pcm(&utt);
                        vosk_engine.decode_full_with_confidence(&boosted)
                    }
                } else {
                    let streamed_fast = vosk_engine.finish_fast_stream();
                    if let Some((stream_text, stream_confidence)) =
                        streamed_fast.filter(|(stream_text, _)| !stream_text.trim().is_empty())
                    {
                        (stream_text, stream_confidence)
                    } else {
                        vosk_engine.decode_fast_with_confidence(&utt)
                    }
                };
                if text.is_empty() && whisper_enabled && is_whisper {
                    let boosted = boost_whisper_pcm(&utt);
                    (text, _confidence) = vosk_engine.decode_full_with_confidence(&boosted);
                }
                let stt_ms = t0.elapsed().as_millis() as u64;
                let clean = normalize_ru(&text.replace("[unk]", ""));

                // If user pressed the button while final STT was finishing, abort immediately.
                if std::path::Path::new("/var/run/atrios/assistant_button").exists() {
                    let _ = std::fs::remove_file("/var/run/atrios/assistant_button");
                    info!("atri-listener: hardware button -> cancelled during STT");
                    active_until = None;
                    thinking_until = None;
                    utt.clear();
                    let _ = sender.emit(AtriMessage::stop());
                    trigger_light(&["ring", "off"]);
                    trigger_light(&["screen", "clock"]);
                    continue;
                }

                if clean.is_empty() {
                    if let Some(deadline) = active_until {
                        // Keep listening if there is still plenty of time left in the active window.
                        if Instant::now() + Duration::from_millis(1200) < deadline {
                            utt.clear();
                            continue;
                        }
                        active_until = None;
                        let _ = sender.emit(AtriMessage::new(
                            MSG_RECORD_END,
                            json!({"duration_ms": dur_ms, "peak_rms": peak_rms}),
                        ));
                        trigger_light(&["ring", "off"]);
                        trigger_light(&["screen", "clock"]);
                    }
                    utt.clear();
                    continue;
                }

                // 1. Absolute instant stop / barge-in always wins (no double-decode, never hits AI)
                let (stop_wake, stop_rest) = match_configured_wake(&clean, &custom_wake);
                let stop_cand = if stop_wake { stop_rest.as_str() } else { clean.as_str() };
                if !stop_cand.is_empty() && is_stop_phrase(stop_cand) {
                    info!(%clean, stt_ms, "atri-listener: absolute instant stop/barge-in");
                    active_until = None;
                    thinking_until = None;
                    followup_guard_until = None;
                    suppress_followup_until = Some(Instant::now() + Duration::from_secs(2));
                    followup_requested.store(false, Ordering::SeqCst);
                    last_live_text.clear();
                    stable_text_frames = 0;
                    vosk_engine.reset_full_stream();
                    if let Some(orig) = ducked_volume.take() {
                        set_music_dsp_duck(false);
                        set_speaker_volume_async(orig);
                    }
                    let _ = sender.emit(AtriMessage::stop());
                    trigger_light(&["ring", "off"]);
                    trigger_light(&["screen", "clock"]);
                    utt.clear();
                    continue;
                }

                // The OEM spotter handles wake and TTS barge-in before Vosk transcription.
                if is_tts {
                    utt.clear();
                    continue;
                }

                // Active command window begins only after an OEM wake-spotter event.
                if active_until.is_some() {
                    let (wake_prefix, wake_rest) = match_configured_wake(&clean, &custom_wake);
                    let active_text = if wake_prefix { wake_rest } else { clean.clone() };
                    if gemini_live::is_emotion_showcase_text(&active_text) {
                        info!(%active_text, "atri-listener: emotion showcase (non-live)");
                        gemini_live::spawn_emotion_showcase(
                            Arc::clone(&stop_requested),
                            Arc::new(AtomicBool::new(false)),
                            trigger_light,
                            false,
                        );
                        active_until = None;
                        utt.clear();
                        continue;
                    }
                    if active_text.is_empty() {
                        if let Some(deadline) = active_until {
                            if Instant::now() + Duration::from_millis(1200) < deadline {
                                utt.clear();
                                continue;
                            }
                        }
                        active_until = None;
                        let _ = sender.emit(AtriMessage::new(
                            MSG_RECORD_END,
                            json!({"duration_ms": dur_ms, "peak_rms": peak_rms}),
                        ));
                        trigger_light(&["ring", "off"]);
                        trigger_light(&["screen", "clock"]);
                        utt.clear();
                        continue;
                    }
                    if recent_command_matches(&recent_station_command, &active_text) {
                        recent_station_command = None;
                        active_until = None;
                        let _ = sender.emit(AtriMessage::new(
                            MSG_RECORD_END,
                            json!({"duration_ms": dur_ms, "peak_rms": peak_rms}),
                        ));
                        trigger_light(&["ring", "off"]);
                        trigger_light(&["screen", "clock"]);
                        utt.clear();
                        continue;
                    }
                    active_until = None;
                    thinking_until = Some(Instant::now() + Duration::from_secs(12));
                    let _ = sender.emit(AtriMessage::new(
                        MSG_RECORD_END,
                        json!({"duration_ms": dur_ms, "peak_rms": peak_rms}),
                    ));
                    trigger_light(&["ring", "violet_thinking", "30"]);
                    trigger_light(&["screen", "eyes", "thinking"]);
                    // Multi-speaker acoustic voiceprint ID (up to 5-8 sequential voices).
                    let sp_match = voiceprints.identify_or_enroll_pcm(&utt, true);
                    let (speaker_id, speaker_name, speaker_score, speaker_neural) = sp_match
                        .as_ref()
                        .map(|m| (m.id.clone(), m.name.clone(), m.score, m.neural))
                        .unwrap_or_else(|| ("speaker_1".into(), "Собеседник 1".into(), 0.0, false));
                    let low_ut = active_text.to_lowercase().replace('ё', "е");
                    let low_trim = low_ut.trim().trim_matches(|c: char| !c.is_alphanumeric() && c != ' ');

                    // Finish interactive "Кто я?" -> "Как тебя зовут?" enrollment flow
                    if let Some(deadline) = pending_name_enroll_until.take() {
                        if Instant::now() <= deadline {
                            if matches!(low_trim, "стоп" | "отмена" | "не надо" | "нет" | "не хочу" | "потом") {
                                let _ = sender.emit(AtriMessage::speak("Хорошо, не запоминаю.", "ru-ru", is_whisper));
                                utt.clear();
                                continue;
                            }
                            let raw_name = low_trim
                                .strip_prefix("меня зовут ")
                                .or_else(|| low_trim.strip_prefix("зови меня "))
                                .or_else(|| low_trim.strip_prefix("мое имя "))
                                .or_else(|| low_trim.strip_prefix("я "))
                                .unwrap_or(low_trim)
                                .trim();
                            let words_ok = raw_name.split_whitespace().count() <= 2;
                            if !raw_name.is_empty() && raw_name.len() <= 32 && words_ok {
                                let cap: String = {
                                    let mut ch = raw_name.chars();
                                    match ch.next() {
                                        Some(f) => f.to_uppercase().collect::<String>() + ch.as_str(),
                                        None => String::new(),
                                    }
                                };
                                let reply = if let Some(m) = voiceprints.enroll_named_pcm(&utt, &cap, true) {
                                    format!("Приятно познакомиться, {}! Я запомнила твой голос.", m.name)
                                } else {
                                    format!("Хорошо, запомнила, тебя зовут {cap}!")
                                };
                                let _ = sender.emit(AtriMessage::speak(reply, "ru-ru", is_whisper));
                                utt.clear();
                                continue;
                            }
                        }
                    }

                    let enroll_name = low_trim
                        .strip_prefix("запомни мой голос как ")
                        .or_else(|| low_trim.strip_prefix("запиши мой голос как "))
                        .or_else(|| low_trim.strip_prefix("меня зовут "))
                        .map(|s| s.trim().trim_matches(|c: char| !c.is_alphabetic() && c != ' '));
                    if let Some(name) = enroll_name {
                        if !name.is_empty() && name.len() <= 32 {
                            let cap: String = {
                                let mut ch = name.chars();
                                match ch.next() {
                                    Some(f) => f.to_uppercase().collect::<String>() + ch.as_str(),
                                    None => String::new(),
                                }
                            };
                            let reply = if let Some(m) = voiceprints.enroll_named_pcm(&utt, &cap, true) {
                                format!("Запомнила твой голос, {}!", m.name)
                            } else {
                                "Скажи фразу чуть длиннее, чтобы я запомнила голос.".into()
                            };
                            let _ = sender.emit(AtriMessage::speak(reply, "ru-ru", is_whisper));
                            utt.clear();
                            continue;
                        }
                    }
                    if matches!(low_trim, "кто я" | "кто говорит" | "как меня зовут" | "узнай мой голос" | "ты меня знаешь") {
                        let reply = if speaker_name.starts_with("Собеседник") {
                            pending_name_enroll_until = Some(Instant::now() + Duration::from_secs(18));
                            active_until = Some(Instant::now() + Duration::from_secs(18));
                            "Я пока тебя не знаю, но я могу тебя запомнить. Как тебя зовут?".to_string()
                        } else {
                            format!("По голосу ты {speaker_name}!")
                        };
                        let _ = sender.emit(AtriMessage::speak(reply, "ru-ru", is_whisper));
                        utt.clear();
                        continue;
                    }
                    if matches!(low_trim, "забудь мой голос" | "удали мой голос") {
                        let _ = voiceprints.forget_speaker(&speaker_id, true);
                        let _ = sender.emit(AtriMessage::speak("Хорошо, я удалила твой голосовой профиль.", "ru-ru", is_whisper));
                        utt.clear();
                        continue;
                    }
                    if !speaker_name.starts_with("Собеседник") && speaker_score >= 0.45 {
                        last_speaker_name = Some(speaker_name.clone());
                    }
                    info!(text = %active_text, stt_ms, is_whisper, %speaker_id, %speaker_name, speaker_score, speaker_neural, "atri-listener: emitting active utterance");
                    let _ = sender.emit(AtriMessage::new(
                        MSG_UTTERANCE,
                        json!({
                            "utterances": [active_text],
                            "lang": "ru-ru",
                            "whisper": is_whisper,
                            "stt_ms": stt_ms,
                            "peak_rms": peak_rms,
                            "noise_rms": noise_rms,
                            "speaker_id": speaker_id,
                            "speaker_name": speaker_name,
                            "speaker_score": speaker_score,
                        }),
                    ));
                    utt.clear();
                    continue;
                }

                // 4. Idle speech can still contain a standalone fast command.
                if is_quick_command(&clean) {
                    if recent_command_matches(&recent_station_command, &clean) {
                        recent_station_command = None;
                        utt.clear();
                        continue;
                    }
                    let full = normalize_ru(&vosk_engine.decode_full(&utt));
                    if is_quick_command(&full) || (is_whisper && is_quick_command(&clean)) {
                        let cmd_text = if is_quick_command(&full) { full } else { clean };
                        info!(%cmd_text, stt_ms, is_whisper, "atri-listener: quick command");
                        let _ = sender.emit(AtriMessage::new(
                            MSG_UTTERANCE,
                            json!({
                                "utterances": [cmd_text],
                                "lang": "ru-ru",
                                "whisper": is_whisper,
                                "quick_command": true,
                                "stt_ms": stt_ms,
                            }),
                        ));
                    }
                    utt.clear();
                    continue;
                }

                utt.clear();
            }
        }
    });
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let (sender, rx) = bus_channel();
    let tts_speaking = Arc::new(AtomicBool::new(false));
    let stop_requested = Arc::new(AtomicBool::new(false));
    let followup_requested = Arc::new(AtomicBool::new(false));
    let stop_epoch_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let tts_ended_epoch_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
    spawn_audio_loop(
        sender,
        Arc::clone(&tts_speaking),
        Arc::clone(&stop_requested),
        Arc::clone(&followup_requested),
        Arc::clone(&tts_ended_epoch_ms),
    );
    let plugin = ListenerPlugin {
        tts_speaking,
        stop_requested,
        followup_requested,
        stop_epoch_ms,
        tts_ended_epoch_ms,
    };
    run_service_plugin(plugin, rx).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_buffer_enforces_hard_upper_bound() {
        let mut buf = Vec::new();
        let chunk = vec![0u8; 4096];
        let mut hit = false;
        for _ in 0..100 {
            if push_bounded_utterance(&mut buf, &chunk) {
                hit = true;
                break;
            }
        }
        assert!(hit);
        assert_eq!(buf.len(), MAX_UTTERANCE_BYTES);
    }

    #[test]
    fn dual_vqe_deinterleave_selects_clean_or_bnr_channel() {
        let stereo = [1u8, 0, 9, 0, 2, 0, 10, 0];
        assert_eq!(deinterleave_dual_vqe(&stereo, false), vec![1, 0, 2, 0]);
        assert_eq!(deinterleave_dual_vqe(&stereo, true), vec![9, 0, 10, 0]);
    }

    #[test]
    fn wake_and_negative_words_behave_strictly() {
        assert_eq!(match_wake("атри", "атри"), (true, true, "".into()));
        assert_eq!(
            match_wake("атри который час", "атри"),
            (true, true, "который час".into())
        );
        assert_eq!(match_wake("арти", "атри"), (true, false, "".into()));
        for neg in ["арбуз", "армия", "адрес", "апрель", "андрей", "артем"] {
            assert_eq!(match_wake(neg, "атри").0, false, "false wake on {neg}");
        }
        for neg_q in ["пиши", "дыши", "гром", "короче"] {
            assert!(!is_quick_command(neg_q), "false quick command on {neg_q}");
        }
        assert!(is_quick_command("тише"));
        assert!(is_quick_command("громче"));
        assert!(is_quick_command("лайк"));
        assert!(is_quick_command("дизлайк"));
        assert_eq!(canonical_fast_command("лайк"), Some("лайк"));
        assert_eq!(canonical_fast_command("дизлайк"), Some("дизлайк"));
        assert_eq!(canonical_fast_command("не нравится"), Some("дизлайк"));
        assert_eq!(canonical_fast_command("включи блютуз"), Some("включи блютуз"));
        assert_eq!(canonical_fast_command("выключи блютуз"), Some("выключи блютуз"));
        assert!(is_quick_command("включи блютуз"));
        assert!(is_stop_phrase("стоп"));
        assert_eq!(match_takt_wake("а три", "атри"), None);
        assert_eq!(match_takt_wake("а три арбуза", "атри"), None);
        assert_eq!(match_takt_wake("в три арбуза", "атри"), None);
        assert_eq!(match_takt_wake("атри включи музыку", "атри"), Some("включи музыку".into()));
        assert_eq!(match_takt_wake("о кей атри громче", "окей атри"), Some("громче".into()));
        assert_eq!(match_takt_wake("астра", "астра"), Some("".into()));
        assert_eq!(match_takt_wake("астра который час", "астра"), Some("который час".into()));
        assert_eq!(match_takt_wake("стела включи музыку", "стелла"), Some("включи музыку".into()));
        assert!(parse_realtime_mode_json(r#"{"plugins":{"atri-persona":{"provider":"gemini_live"}}}"#));
        assert!(parse_realtime_mode_json(r#"{"plugins":{"atri-persona":{"realtime_mode":true}}}"#));
        assert!(!parse_realtime_mode_json(r#"{"plugins":{"atri-persona":{"provider":"gemini"}}}"#));
        for neg_w in ["смотри", "натри", "три часа", "два три", "атриум"] {
            assert_eq!(match_takt_wake(neg_w, "атри"), None, "false takt wake on {neg_w}");
        }
    }

    #[test]
    fn whisper_boost_raises_quiet_signal_without_clipping() {
        let mut quiet = Vec::new();
        for i in 0..512 {
            let s = ((i as f32 * 0.1).sin() * 200.0) as i16;
            quiet.extend_from_slice(&s.to_le_bytes());
        }
        let before = frame_rms(&quiet);
        let after = frame_rms(&boost_whisper_pcm(&quiet));
        assert!(after > before * 5.0);
        assert!(after < 20000.0);
    }
}
