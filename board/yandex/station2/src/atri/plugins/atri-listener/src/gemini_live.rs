use atri_plugin_sdk::music_services::{match_radio_preset, BUILTIN_RADIO_PRESETS};
use atri_plugin_sdk::{AtriMessage, BusSender, MSG_SPEAK};
use base64::Engine;
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::{info, warn};

const SETTINGS_PATH: &str = "/var/lib/atrios/atri/plugin-settings.json";
const ALARMS_FILE: &str = "/var/lib/atrios/alarms.json";
const RADIO_STATUS_FILE: &str = "/var/run/atrios/radio_status.json";
const HOST: &str = "generativelanguage.googleapis.com";
const DEFAULT_MODELS: &[&str] = &[
    "models/gemini-4-live",
    "models/gemini-3.8-live",
    "models/gemini-2.5-flash-native-audio-latest",
];
const SLICE_BYTES: usize = 1920; // 40ms @ 24kHz S16_LE mono
const START_PREBUFFER_BYTES: usize = 7680; // 160ms prebuffer
const LIP_DELAY_SLICES: usize = 2; // ~80ms delay matching ALSA 120ms buffer
const WHISPER_OUT_GAIN: f32 = 0.42;

const EMO_DEFAULT: u8 = 0;
const EMO_HAPPY: u8 = 1;
const EMO_SAD: u8 = 2;
const EMO_ANGRY: u8 = 3;
const EMO_SURPRISED: u8 = 4;

type TlsStream = StreamOwned<ClientConnection, TcpStream>;

enum PlayCmd {
    Pcm(Vec<u8>),
    Flush,
    Interrupt,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DeferredMusicAction {
    Wave(Option<String>),
    TrackId(String),
    Search(String),
    Likes,
    Radio(String),
}

pub struct LiveSession {
    tx_pcm: SyncSender<Vec<u8>>,
    stop: Arc<AtomicBool>,
    pub speaking: Arc<AtomicBool>,
    pub done: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LiveSession {
    pub fn start(
        trailing: &str,
        initial_whisper: bool,
        speaker_name: Option<String>,
        tts_speaking: Arc<AtomicBool>,
        sender: BusSender,
        on_light: fn(&[&str]),
    ) -> Option<Self> {
        let (tx_pcm, rx_pcm) = mpsc::sync_channel::<Vec<u8>>(128);
        let stop = Arc::new(AtomicBool::new(false));
        let speaking = Arc::new(AtomicBool::new(false));
        let done = Arc::new(AtomicBool::new(false));

        let stop_t = Arc::clone(&stop);
        let sp_t = Arc::clone(&speaking);
        let done_t = Arc::clone(&done);
        let tts_t = Arc::clone(&tts_speaking);
        let initial_text = trailing.trim().to_string();

        let handle = std::thread::spawn(move || {
            run_live_worker(
                initial_text,
                initial_whisper,
                speaker_name,
                rx_pcm,
                stop_t,
                sp_t,
                done_t,
                tts_t,
                sender,
                on_light,
            );
        });

        Some(Self {
            tx_pcm,
            stop,
            speaking,
            done,
            handle: Some(handle),
        })
    }

    pub fn feed(&self, pcm: &[u8]) {
        if !self.done.load(Ordering::SeqCst) {
            let _ = self.tx_pcm.try_send(pcm.to_vec());
        }
    }

    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        kill_orphan_live_aplay();
        drop(self.tx_pcm);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn build_system_prompt(speaker_name: Option<&str>) -> String {
    let time_str = Command::new("/bin/date")
        .arg("+%H:%M")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "неизвестно".into());
    let vol_str = std::fs::read_to_string("/var/lib/atrios/volume")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "50".into());

    let speaker_ctx = speaker_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|n| format!(" Собеседника зовут {n} (по голосу CAM++), можно иногда обращаться по имени."))
        .unwrap_or_default();

    format!(
        "Ты Атри — живой, тёплый и эмоциональный голосовой помощник на колонке Яндекс Станция Макс под управлением AtriOS. \
Текущее время: {time_str}. Текущая громкость: {vol_str}%.{speaker_ctx} \
Всегда отвечай по-русски, кратко и естественно (1–2 предложения, если не просят подробнее). Не используй markdown и списки. \
Передавай эмоции голосом и интонацией: радуйся, когда тема приятная, сочувствуй, когда грустная. \
У тебя есть встроенные инструменты управления колонкой — ВСЕГДА вызывай нужный инструмент, когда пользователь просит: \
- play_wave(mood) — включить Мою волну (с настроением/жанром или без). Коротко отвечай «Включаю мою волну!» (или по ситуации, например «Включаю спокойную волну!»). НЕ упоминай «Мою волну», если пользователь сам не сказал слово «волна». \
- play_music(query) — найти и включить конкретную песню, трек или исполнителя. Передавай query в именительном падеже (например «включи Дмитрия Маликова» -> query=\"Дмитрий Маликов\", «включи Цоя Группу крови» -> query=\"Кино Группа крови\"). Инструмент вернёт найденный трек — назови его коротко («Включаю: ...!»), либо честно скажи, если не найдено. \
- play_likes() — включить любимые треки / лайки. \
- play_radio(station) — включить интернет-радио (например «Европа Плюс», «Радио Рекорд»). Для радио и FM ВСЕГДА вызывай play_radio, а не play_music! \
- music_control(action) — play, pause, next, prev, like, dislike, repeat, stop. Если просят выключить музыку или поставить на паузу — вызывай pause и отвечай предельно кратко («Выключила.» / «На паузе.»). \
- set_volume(percent) / adjust_volume(delta) — громкость. \
- set_timer(seconds) / cancel_timer() / set_alarm(hour, minute) / cancel_alarms() — таймеры и будильники. \
- set_bluetooth(enabled) — Bluetooth-колонка. \
- set_emotion(emotion) / show_emotions() — эмоции на мини-экране. \
Говори обычным живым голосом; переходи на шёпот только если пользователь явно просит говорить шёпотом или шепнуть, и не используй слова «тихонечко», «тихонько», «секрет»."
    )
}

fn live_tool_declarations() -> Value {
    json!([
        {
            "name": "play_wave",
            "description": "Включить Мою волну в Яндекс Музыке (обычную или по настроению/жанру/занятию).",
            "parameters": {
                "type": "OBJECT",
                "properties": {
                    "mood": {
                        "type": "STRING",
                        "description": "Необязательный seed: mood:energetic, mood:sad, mood:calm, mood:love, activity:party, activity:run, activity:work-background, activity:sleep, activity:driving, genre:rock, genre:pop, genre:rap, genre:electronic, genre:jazz, genre:classical, genre:lofi, genre:indie, genre:metal или пустая строка."
                    }
                }
            }
        },
        {
            "name": "play_music",
            "description": "Найти и включить конкретную песню, трек или исполнителя в Яндекс Музыке.",
            "parameters": {
                "type": "OBJECT",
                "properties": {
                    "query": {
                        "type": "STRING",
                        "description": "Чистый запрос в именительном падеже: исполнитель и/или название трека, например 'Дмитрий Маликов' или 'Кино Группа крови'."
                    }
                },
                "required": ["query"]
            }
        },
        {
            "name": "play_likes",
            "description": "Включить любимые треки (Мне нравится) в Яндекс Музыке.",
            "parameters": { "type": "OBJECT", "properties": {} }
        },
        {
            "name": "play_radio",
            "description": "Включить интернет-радио или FM-станцию (например Европа Плюс, Радио Рекорд, Русское Радио, Наше Радио, Хит FM).",
            "parameters": {
                "type": "OBJECT",
                "properties": {
                    "station": {
                        "type": "STRING",
                        "description": "Название радиостанции или пустая строка для станции по умолчанию."
                    }
                }
            }
        },
        {
            "name": "music_control",
            "description": "Управление воспроизведением музыки и радио: пауза/выключение, продолжение, следующий/предыдущий трек, лайк, дизлайк, повтор.",
            "parameters": {
                "type": "OBJECT",
                "properties": {
                    "action": {
                        "type": "STRING",
                        "enum": ["play", "pause", "next", "prev", "like", "dislike", "repeat", "stop"]
                    }
                },
                "required": ["action"]
            }
        },
        {
            "name": "set_volume",
            "description": "Установить точную громкость колонки в процентах (5..100).",
            "parameters": {
                "type": "OBJECT",
                "properties": {
                    "percent": { "type": "INTEGER" }
                },
                "required": ["percent"]
            }
        },
        {
            "name": "adjust_volume",
            "description": "Изменить громкость относительно текущей: +15 громче, -15 тише.",
            "parameters": {
                "type": "OBJECT",
                "properties": {
                    "delta": { "type": "INTEGER" }
                },
                "required": ["delta"]
            }
        },
        {
            "name": "set_timer",
            "description": "Поставить таймер на указанное число секунд.",
            "parameters": {
                "type": "OBJECT",
                "properties": {
                    "seconds": { "type": "INTEGER" }
                },
                "required": ["seconds"]
            }
        },
        {
            "name": "cancel_timer",
            "description": "Отменить активный таймер.",
            "parameters": { "type": "OBJECT", "properties": {} }
        },
        {
            "name": "set_alarm",
            "description": "Поставить будильник на заданный час (0..23) и минуту (0..59).",
            "parameters": {
                "type": "OBJECT",
                "properties": {
                    "hour": { "type": "INTEGER" },
                    "minute": { "type": "INTEGER" }
                },
                "required": ["hour", "minute"]
            }
        },
        {
            "name": "cancel_alarms",
            "description": "Отменить все будильники.",
            "parameters": { "type": "OBJECT", "properties": {} }
        },
        {
            "name": "set_bluetooth",
            "description": "Включить или выключить режим Bluetooth-колонки.",
            "parameters": {
                "type": "OBJECT",
                "properties": {
                    "enabled": { "type": "BOOLEAN" }
                },
                "required": ["enabled"]
            }
        },
        {
            "name": "set_emotion",
            "description": "Показать конкретную эмоцию на мини-экране колонки.",
            "parameters": {
                "type": "OBJECT",
                "properties": {
                    "emotion": {
                        "type": "STRING",
                        "enum": ["happy", "sad", "angry", "surprised", "love", "wink", "cool", "confused", "default"]
                    }
                },
                "required": ["emotion"]
            }
        },
        {
            "name": "show_emotions",
            "description": "Показать демонстрацию всех эмоций на мини-экране.",
            "parameters": { "type": "OBJECT", "properties": {} }
        }
    ])
}

fn kill_orphan_live_aplay() {
    let _ = Command::new("/usr/bin/pkill")
        .args(["-9", "-f", "aplay -q -D default -t raw -f S16_LE -r 24000"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn url_encode_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for b in key.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn load_config() -> Result<(String, String, Vec<String>), String> {
    let raw = std::fs::read_to_string(SETTINGS_PATH).map_err(|e| format!("read settings: {e}"))?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| format!("parse settings: {e}"))?;
    let plugins = v.get("plugins");
    let p = plugins
        .and_then(|pl| pl.get("atri-persona").or_else(|| pl.get("ovos-persona")))
        .ok_or_else(|| "missing persona config".to_string())?;
    let key = p
        .get("gemini_api_key")
        .or_else(|| p.get("api_token"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if key.is_empty() {
        return Err("missing gemini api key".into());
    }
    let voice = p
        .get("tts_voice")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Aoede")
        .to_string();
    let mut models = Vec::new();
    if let Some(m) = p.get("live_model").and_then(|x| x.as_str()).map(str::trim) {
        if !m.is_empty() {
            models.push(if m.starts_with("models/") {
                m.to_string()
            } else {
                format!("models/{m}")
            });
        }
    }
    for m in DEFAULT_MODELS {
        if !models.iter().any(|x| x == m) {
            models.push((*m).to_string());
        }
    }
    Ok((key, voice, models))
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        if f.read_exact(&mut out).is_ok() {
            return out;
        }
    }
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for (i, b) in out.iter_mut().enumerate() {
        *b = ((ns >> ((i % 16) * 8)) as u8) ^ (i as u8).wrapping_mul(37);
    }
    out
}

fn build_ws_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mask = random_bytes::<4>();
    let n = payload.len();
    let mut out = Vec::with_capacity(n + 14);
    out.push(0x80 | (opcode & 0x0F));
    if n < 126 {
        out.push(0x80 | n as u8);
    } else if n < 65536 {
        out.push(0x80 | 126);
        out.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(n as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    for (i, &b) in payload.iter().enumerate() {
        out.push(b ^ mask[i & 3]);
    }
    out
}

fn ws_send(stream: &mut TlsStream, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let frame = build_ws_frame(opcode, payload);
    let _ = stream.sock.set_write_timeout(Some(Duration::from_secs(5)));
    stream.write_all(&frame)?;
    stream.flush()
}

fn read_exact_partial(stream: &mut TlsStream, buf: &mut Vec<u8>, need: usize) -> io::Result<bool> {
    let mut tmp = [0u8; 4096];
    while buf.len() < need {
        let take = (need - buf.len()).min(tmp.len());
        match stream.read(&mut tmp[..take]) {
            Ok(0) => {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "ws closed"));
            }
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                return Ok(false);
            }
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

struct WsReader {
    stage: u8,
    op: u8,
    masked: bool,
    need: usize,
    hdr: Vec<u8>,
    ext: Vec<u8>,
    mask_b: Vec<u8>,
    payload: Vec<u8>,
}

impl WsReader {
    fn new() -> Self {
        Self {
            stage: 0,
            op: 0,
            masked: false,
            need: 0,
            hdr: Vec::with_capacity(2),
            ext: Vec::with_capacity(8),
            mask_b: Vec::with_capacity(4),
            payload: Vec::with_capacity(16384),
        }
    }

    fn poll_frame(&mut self, stream: &mut TlsStream) -> io::Result<Option<(u8, Vec<u8>)>> {
        if self.stage == 0 {
            if !read_exact_partial(stream, &mut self.hdr, 2)? {
                return Ok(None);
            }
            self.op = self.hdr[0] & 0x0F;
            self.masked = (self.hdr[1] & 0x80) != 0;
            let ln = (self.hdr[1] & 0x7F) as usize;
            self.hdr.clear();
            if ln == 126 {
                self.need = 2;
                self.ext.clear();
                self.stage = 1;
            } else if ln == 127 {
                self.need = 8;
                self.ext.clear();
                self.stage = 1;
            } else {
                self.need = ln;
                self.mask_b.clear();
                self.payload.clear();
                self.stage = if self.masked { 2 } else { 3 };
            }
        }
        if self.stage == 1 {
            if !read_exact_partial(stream, &mut self.ext, self.need)? {
                return Ok(None);
            }
            self.need = if self.ext.len() == 2 {
                u16::from_be_bytes([self.ext[0], self.ext[1]]) as usize
            } else {
                let mut a = [0u8; 8];
                a.copy_from_slice(&self.ext[..8]);
                u64::from_be_bytes(a) as usize
            };
            self.ext.clear();
            self.mask_b.clear();
            self.payload.clear();
            self.stage = if self.masked { 2 } else { 3 };
        }
        if self.stage == 2 {
            if !read_exact_partial(stream, &mut self.mask_b, 4)? {
                return Ok(None);
            }
            self.stage = 3;
        }
        if self.stage == 3 {
            if self.need > 0 && !read_exact_partial(stream, &mut self.payload, self.need)? {
                return Ok(None);
            }
            let mut data = std::mem::take(&mut self.payload);
            if self.masked && self.mask_b.len() == 4 {
                for (i, b) in data.iter_mut().enumerate() {
                    *b ^= self.mask_b[i & 3];
                }
            }
            self.mask_b.clear();
            self.stage = 0;
            return Ok(Some((self.op, data)));
        }
        Ok(None)
    }
}

fn connect_once(
    cfg: &Arc<ClientConfig>,
    addr: &std::net::SocketAddr,
    path: &str,
    model: &str,
    voice: &str,
    sys_text: &str,
    with_tools: bool,
) -> Result<TlsStream, String> {
    let tcp = TcpStream::connect_timeout(addr, Duration::from_secs(8))
        .map_err(|e| format!("tcp: {e}"))?;
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = tcp.set_write_timeout(Some(Duration::from_secs(5)));
    let sni = ServerName::try_from(HOST).map_err(|e| format!("sni: {e}"))?;
    let conn = ClientConnection::new(Arc::clone(cfg), sni).map_err(|e| format!("tls init: {e}"))?;
    let mut stream = StreamOwned::new(conn, tcp);

    let wskey = base64::engine::general_purpose::STANDARD.encode(random_bytes::<16>());
    let req = format!(
        "GET {path} HTTP/1.1\r\n\
         Host: {HOST}\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Key: {wskey}\r\n\
         Sec-WebSocket-Version: 13\r\n\r\n"
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("ws req: {e}"))?;
    stream.flush().map_err(|e| format!("ws flush: {e}"))?;

    let mut resp = Vec::with_capacity(1024);
    let mut b = [0u8; 512];
    while !resp.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut b).map_err(|e| format!("ws resp: {e}"))?;
        if n == 0 {
            return Err("handshake EOF".into());
        }
        resp.extend_from_slice(&b[..n]);
        if resp.len() > 8192 {
            return Err("handshake too large".into());
        }
    }
    let status_line = resp
        .split(|&x| x == b'\r')
        .next()
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .unwrap_or_default();
    if !status_line.contains("101") {
        return Err(status_line);
    }

    let mut setup_inner = json!({
        "model": model,
        "generationConfig": {
            "responseModalities": ["AUDIO"],
            "speechConfig": {
                "voiceConfig": {
                    "prebuiltVoiceConfig": { "voiceName": voice }
                }
            }
        },
        "inputAudioTranscription": {},
        "outputAudioTranscription": {},
        "systemInstruction": {
            "parts": [{ "text": sys_text }]
        }
    });
    if with_tools {
        setup_inner["tools"] = json!([{ "functionDeclarations": live_tool_declarations() }]);
    }
    let setup = json!({ "setup": setup_inner });
    ws_send(&mut stream, 0x1, setup.to_string().as_bytes())
        .map_err(|e| format!("setup send: {e}"))?;

    let mut reader = WsReader::new();
    let setup_deadline = Instant::now() + Duration::from_secs(8);
    let (op, body) = loop {
        if let Some(frame) = reader
            .poll_frame(&mut stream)
            .map_err(|e| format!("setup recv: {e}"))?
        {
            break frame;
        }
        if Instant::now() >= setup_deadline {
            return Err("setup timeout".into());
        }
    };
    if op == 0x8 {
        return Err(format!("closed on setup: {}", String::from_utf8_lossy(&body)));
    }
    let _ = stream.sock.set_read_timeout(Some(Duration::from_millis(25)));
    Ok(stream)
}

fn connect_live(
    key: &str,
    voice: &str,
    models: &[String],
    speaker_name: Option<&str>,
) -> Result<(TlsStream, String, bool), String> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let cfg = Arc::new(
        ClientConfig::builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    let path = format!(
        "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent?key={}",
        url_encode_key(key)
    );
    let addr = (HOST, 443)
        .to_socket_addrs()
        .map_err(|e| format!("dns: {e}"))?
        .next()
        .ok_or_else(|| "dns empty".to_string())?;
    let sys_text = build_system_prompt(speaker_name);

    let mut last_err = String::new();
    for model in models {
        match connect_once(&cfg, &addr, &path, model, voice, &sys_text, true) {
            Ok(stream) => return Ok((stream, model.clone(), true)),
            Err(e) => {
                warn!(%model, %e, "gemini-live connect with tools failed; retrying without tools");
                match connect_once(&cfg, &addr, &path, model, voice, &sys_text, false) {
                    Ok(stream) => return Ok((stream, model.clone(), false)),
                    Err(e2) => {
                        warn!(%model, %e2, "gemini-live connect failed");
                        last_err = format!("{model}: {e2}");
                    }
                }
            }
        }
    }
    Err(last_err)
}

pub fn chunk_rms(pcm: &[u8]) -> f32 {
    let n = pcm.len() / 2;
    if n == 0 {
        return 0.0;
    }
    let step = (n / 128).max(1);
    let mut sum = 0.0f64;
    let mut cnt = 0usize;
    let mut i = 0;
    while i < n {
        let s = i16::from_le_bytes([pcm[i * 2], pcm[i * 2 + 1]]) as f64;
        sum += s * s;
        cnt += 1;
        i += step;
    }
    ((sum / cnt.max(1) as f64).sqrt() / 10000.0) as f32
}

pub fn lip_sync_level(pcm: &[u8]) -> f32 {
    let rms_s16 = chunk_rms(pcm) * 10000.0;
    let norm = (rms_s16 / 3800.0).clamp(0.0, 1.0);
    if norm < 0.06 {
        0.0
    } else {
        norm
    }
}

fn scale_pcm_s16(pcm: &[u8], gain: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity(pcm.len());
    for c in pcm.chunks_exact(2) {
        let s = i16::from_le_bytes([c[0], c[1]]) as f32;
        let scaled = (s * gain).clamp(-32767.0, 32767.0) as i16;
        out.extend_from_slice(&scaled.to_le_bytes());
    }
    out
}

fn boost_whisper_mic_chunk(pcm: &[u8]) -> Vec<u8> {
    let rms = chunk_rms(pcm) * 10000.0 / 32768.0;
    if rms <= 0.0018 || rms >= 0.032 {
        return pcm.to_vec();
    }
    let gain = (0.045 / rms).min(5.0);
    scale_pcm_s16(pcm, gain)
}

fn normalize_ru_phrase(text: &str) -> String {
    text.to_lowercase()
        .replace('ё', "е")
        .chars()
        .map(|c| if c.is_alphanumeric() || c.is_whitespace() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn match_my_wave(text: &str) -> Option<Option<&'static str>> {
    let s = normalize_ru_phrase(text);
    let is_wave = s.contains("мою волну")
        || s.contains("моя волна")
        || s.contains("твою волну")
        || s == "включи волну"
        || s == "играй волну"
        || s == "поставь волну";
    if !is_wave {
        return None;
    }
    const TABLE: &[(&[&str], &str)] = &[
        (&["энергич", "бодр", "драйв", "пободрее", "повеселее", "весел", "радост", "позитив"], "mood:energetic"),
        (&["грустн", "печаль", "лирич", "меланхол", "тоск"], "mood:sad"),
        (&["лайтов", "лайт", "спокойн", "чиллаут", "чилл", "релакс", "тихо", "отдых", "мягк"], "mood:calm"),
        (&["романт", "любв", "нежно", "влюблен"], "mood:love"),
        (&["вечерин", "танцев", "тусов", "диско", "клуб"], "activity:party"),
        (&["бег", "трениров", "спорт", "зал", "фитнес", "воркаут"], "activity:run"),
        (&["работ", "учеб", "фокус", "фон", "концентрац"], "activity:work-background"),
        (&["для сна", "перед сном", "колыбель", "заснут", "спат"], "activity:sleep"),
        (&["дорог", "машин", "поездк", "рул"], "activity:driving"),
        (&["рок", "rock"], "genre:rock"),
        (&["поп", "pop"], "genre:pop"),
        (&["рэп", "реп", "хип хоп", "rap"], "genre:rap"),
        (&["электрон", "техно", "хаус", "electronic"], "genre:electronic"),
        (&["джаз", "jazz"], "genre:jazz"),
        (&["классик", "classical"], "genre:classical"),
        (&["лоуфай", "лофай", "lofi"], "genre:lofi"),
        (&["инди", "indie"], "genre:indie"),
    ];
    for &(keys, seed) in TABLE {
        if keys.iter().any(|k| s.contains(k)) {
            return Some(Some(seed));
        }
    }
    Some(None)
}

pub fn is_instant_music_pause(text: &str) -> bool {
    let s = normalize_ru_phrase(text);
    matches!(
        s.as_str(),
        "пауза"
            | "паузу"
            | "на паузу"
            | "поставь паузу"
            | "сделай паузу"
            | "приостанови"
            | "выключай"
            | "выключи"
            | "выключаю"
            | "выключи музыку"
            | "выключай музыку"
            | "музыку выключи"
            | "останови музыку"
            | "музыку на паузу"
            | "поставь на паузу"
            | "хватит музыки"
            | "выключи радио"
            | "останови радио"
            | "стоп радио"
            | "стоп музыка"
    ) || s.contains("выключи музыку")
        || s.contains("выключай музыку")
        || s.contains("останови музыку")
        || s.contains("поставь на паузу")
        || s.contains("музыку на паузу")
        || s.contains("выключи радио")
        || s.contains("останови радио")
}

pub fn match_music_search(text: &str) -> Option<String> {
    let s = normalize_ru_phrase(text);
    for prefix in [
        "включи песню ",
        "поставь песню ",
        "включи трек ",
        "поставь трек ",
        "найди песню ",
        "найди трек ",
        "сыграй песню ",
        "сыграй ",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            let q = rest.trim();
            if !q.is_empty() && q.len() <= 140 {
                return Some(q.to_string());
            }
        }
    }
    for prefix in ["включи ", "поставь "] {
        if let Some(rest) = s.strip_prefix(prefix) {
            let q = rest.trim();
            if q.is_empty() || q.len() > 140 {
                continue;
            }
            const NON_SEARCH: &[&str] = &[
                "волн", "радио", "фм", "fm", "лайк", "любим", "мне нравится", "музык",
                "блютуз", "bluetooth", "повтор", "таймер", "будильник", "паузу", "на паузу",
                "свет", "ламп", "розетк", "режим", "телевизор", "чайник", "кондиционер",
                "экран", "подсветк", "звук", "громк", "тиш", "шепот", "эмоц",
            ];
            if !NON_SEARCH.iter().any(|k| q.contains(k)) {
                return Some(q.to_string());
            }
        }
    }
    None
}

pub fn is_direct_local_command(text: &str) -> bool {
    let s = normalize_ru_phrase(text);
    if s.is_empty() {
        return false;
    }
    if is_instant_music_pause(&s)
        || match_my_wave(&s).is_some()
        || match_music_search(&s).is_some()
        || is_emotion_showcase_text(&s)
    {
        return true;
    }
    matches!(
        s.as_str(),
        "дальше"
            | "следующий"
            | "следующий трек"
            | "назад"
            | "предыдущий"
            | "предыдущий трек"
            | "продолжи"
            | "играй"
            | "включи музыку"
            | "лайк"
            | "лайкни"
            | "нравится"
            | "мне нравится"
            | "поставь лайк"
            | "дизлайк"
            | "не нравится"
            | "поставь дизлайк"
            | "повтор"
            | "на повтор"
            | "громче"
            | "погромче"
            | "тише"
            | "потише"
            | "включи любимое"
            | "мои лайки"
            | "любимые треки"
            | "включи лайки"
            | "включи радио"
            | "следующее радио"
            | "предыдущее радио"
            | "включи блютуз"
            | "выключи блютуз"
            | "который час"
            | "сколько времени"
            | "время"
    ) || s.starts_with("громкость ")
        || s.starts_with("поставь громкость ")
        || s.starts_with("включи радио ")
        || s.starts_with("поставь радио ")
        || s.starts_with("поставь таймер ")
        || s.starts_with("таймер на ")
        || s.starts_with("поставь будильник ")
        || s.starts_with("будильник на ")
}

fn spawn_detached(program: &str, args: &[&str]) {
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

fn spawn_music_track_id(track_id: &str) {
    stop_internet_radio();
    spawn_detached("/usr/lib/atrios/ymusic", &["track", track_id.trim()]);
    info!(%track_id, "gemini-live triggered ymusic track by id");
}

fn resolve_music_search_sync(query: &str) -> Result<(String, String, String), String> {
    let q = query.trim().to_string();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let res = (|| -> Result<(String, String, String), String> {
            let out = Command::new("/usr/lib/atrios/ymusic")
                .args(["search-json", &q])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .map_err(|e| format!("spawn search-json: {e}"))?;
            let txt = String::from_utf8_lossy(&out.stdout);
            let v: Value = serde_json::from_str(txt.trim()).map_err(|e| format!("bad json: {e}"))?;
            if v.get("ok").and_then(|x| x.as_bool()) == Some(true) {
                let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string();
                let artist = v.get("artist").and_then(|x| x.as_str()).unwrap_or("").to_string();
                if !id.is_empty() {
                    return Ok((id, artist, title));
                }
            }
            Err(v.get("error").and_then(|x| x.as_str()).unwrap_or("not found").to_string())
        })();
        let _ = tx.send(res);
    });
    rx.recv_timeout(Duration::from_secs(4))
        .unwrap_or_else(|_| Err("search timeout".into()))
}

fn stop_internet_radio() {
    for pid_path in ["/var/run/atrios/radio.pid", "/run/atrios/radio.pid"] {
        if let Ok(pid_txt) = std::fs::read_to_string(pid_path) {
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
        let _ = std::fs::remove_file(pid_path);
    }
    let _ = Command::new("/usr/bin/pkill")
        .args(["-f", "AtriOS-Radio/1.0"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn pause_all_music_now() {
    stop_internet_radio();
    spawn_detached("/usr/lib/atrios/ymusic", &["pause"]);
    info!("immediate music & radio pause executed");
}

fn spawn_my_wave(seed: Option<&str>) {
    stop_internet_radio();
    if let Some(s) = seed.filter(|x| !x.trim().is_empty()) {
        spawn_detached("/usr/lib/atrios/ymusic", &["station", s.trim()]);
    } else {
        spawn_detached("/usr/lib/atrios/ymusic", &["wave"]);
    }
    info!(?seed, "gemini-live triggered ymusic My Wave");
}

fn spawn_music_search(query: &str) {
    stop_internet_radio();
    spawn_detached("/usr/lib/atrios/ymusic", &["search", query.trim()]);
    info!(%query, "gemini-live triggered ymusic search");
}

fn spawn_music_likes() {
    stop_internet_radio();
    spawn_detached("/usr/lib/atrios/ymusic", &["likes"]);
    info!("gemini-live triggered ymusic likes");
}

fn spawn_radio_station(station_query: &str) {
    let preset = if station_query.trim().is_empty() {
        &BUILTIN_RADIO_PRESETS[0]
    } else {
        match_radio_preset(station_query).unwrap_or(&BUILTIN_RADIO_PRESETS[0])
    };
    stop_internet_radio();
    let status = json!({
        "state": "playing",
        "id": preset.id,
        "name": preset.name,
        "url": preset.url,
        "updated_ms": now_epoch_ms(),
    });
    let _ = std::fs::create_dir_all("/var/run/atrios");
    let _ = std::fs::write(RADIO_STATUS_FILE, status.to_string());
    spawn_detached("/usr/lib/atrios/ymusic", &["radio", preset.url]);
    info!(station = preset.name, "gemini-live triggered internet radio");
}

fn set_volume_pct(pct: i32) {
    let v = pct.clamp(5, 100).to_string();
    spawn_detached("/usr/lib/atrios/audio", &["volume", &v]);
}

fn adjust_volume_delta(delta: i32) {
    let cur = std::fs::read_to_string("/var/lib/atrios/volume")
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(50);
    set_volume_pct(cur + delta.clamp(-50, 50));
}

fn control_bluetooth(enable: bool) {
    let _ = std::fs::create_dir_all("/var/run/atrios");
    let _ = std::fs::write(
        "/var/run/atrios/bt_speaker_enabled",
        if enable { "1\n" } else { "0\n" },
    );
    let action = if enable { "bt_on" } else { "bt_off" };
    spawn_detached("/usr/lib/atrios/bt-control", &[action]);
}

fn save_alarm(hour: i64, minute: i64) {
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
        return;
    }
    let mut alarms: Vec<Value> = std::fs::read_to_string(ALARMS_FILE)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
        .unwrap_or_default();
    alarms.retain(|a| {
        !(a.get("hour").and_then(Value::as_i64) == Some(hour)
            && a.get("minute").and_then(Value::as_i64) == Some(minute))
    });
    let next_id = alarms
        .iter()
        .filter_map(|a| a.get("id").and_then(Value::as_i64))
        .max()
        .unwrap_or(0)
        + 1;
    alarms.push(json!({ "id": next_id, "hour": hour, "minute": minute, "enabled": true }));
    if let Ok(serialized) = serde_json::to_string_pretty(&alarms) {
        let _ = std::fs::write(ALARMS_FILE, serialized);
    }
}

fn start_live_timer(secs: u64, tx: BusSender) {
    let clamped = secs.clamp(1, 86_400);
    let end_ms = now_epoch_ms().saturating_add(clamped * 1000);
    let _ = std::fs::create_dir_all("/var/run/atrios");
    let _ = std::fs::write(
        "/var/run/atrios/timer_display.json",
        json!({"end_ms": end_ms, "total_secs": clamped}).to_string(),
    );
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(clamped));
        if std::path::Path::new("/var/run/atrios/timer_display.json").exists() {
            let _ = std::fs::remove_file("/var/run/atrios/timer_display.json");
            let _ = tx.emit(AtriMessage::new(
                MSG_SPEAK,
                json!({
                    "utterance": "Таймер завершён!",
                    "lang": "ru-ru",
                    "whisper": false,
                    "emotion": "happy",
                    "source": "gemini-live-timer",
                    "no_followup": true,
                }),
            ));
        }
    });
}

fn matches_any_prefix(word: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| word.starts_with(p))
}

fn emo_to_u8(emo: &str) -> u8 {
    match emo {
        "happy" => EMO_HAPPY,
        "sad" => EMO_SAD,
        "angry" => EMO_ANGRY,
        "surprised" => EMO_SURPRISED,
        _ => EMO_DEFAULT,
    }
}

fn u8_to_emo(v: u8) -> &'static str {
    match v {
        EMO_HAPPY => "happy",
        EMO_SAD => "sad",
        EMO_ANGRY => "angry",
        EMO_SURPRISED => "surprised",
        _ => "default",
    }
}

pub fn detect_emotion(text: &str) -> &'static str {
    let s = text.to_lowercase().replace('ё', "е");
    let cleaned = normalize_ru_phrase(text);
    let words: Vec<&str> = cleaned.split_whitespace().collect();

    const HAPPY: &[&str] = &[
        "рада", "радост", "радова", "радую", "рады", "отличн", "круто", "супер", "ура",
        "класс", "здорово", "хах", "аха", "смешн", "весел", "озорн", "люблю", "обожаю",
        "прекрасн", "замечательн", "счастлив", "улыб", "поздравля", "успех", "молодец",
        "приятн",
    ];
    const SAD: &[&str] = &[
        "жаль", "грустн", "печаль", "сочувств", "сопережив", "извини", "прости", "увы",
        "тяжело", "обидно", "одиноко", "тоск", "расстро",
    ];
    const ANGRY: &[&str] = &[
        "нельзя", "прекрати", "разозл", "злюсь", "возмущ", "бесит", "ненавиж", "злой",
        "злая", "сержусь",
    ];
    const SURPRISED: &[&str] = &["ого", "вау", "удивительн", "неожиданн", "невероятн"];

    let mut happy = 0i32;
    let mut sad = 0i32;
    let mut angry = 0i32;
    let mut surprised = 0i32;

    for (i, &w) in words.iter().enumerate() {
        let negated = i > 0 && matches!(words[i - 1], "не" | "нет" | "без" | "вовсе");
        if negated {
            continue;
        }
        if matches_any_prefix(w, HAPPY) {
            happy += 1;
        }
        if matches_any_prefix(w, SAD) {
            sad += 1;
        }
        if matches_any_prefix(w, ANGRY) {
            angry += 1;
        }
        if matches_any_prefix(w, SURPRISED) {
            surprised += 1;
        }
    }

    if ["мне очень груст", "мне груст", "очень жаль", "мне жаль", "мне так жаль"]
        .iter()
        .any(|p| s.contains(p))
    {
        sad += 1;
    }
    if s.contains("ничего себе") {
        surprised += 1;
    }
    if s.contains('!') && sad == 0 && angry == 0 && surprised == 0 {
        happy += 1;
    }

    let mut scores = [
        ("happy", happy),
        ("sad", sad),
        ("angry", angry),
        ("surprised", surprised),
    ];
    scores.sort_by(|a, b| b.1.cmp(&a.1));
    let (best_name, best) = scores[0];
    let second = scores[1].1;
    if best == 0 || (second > 0 && best < second + 2) {
        "default"
    } else {
        best_name
    }
}

pub fn is_whisper_request(text: &str) -> Option<bool> {
    let s = text.to_lowercase().replace('ё', "е");
    if ["шепот", "шепни", "пошепчи", "говори тихо", "ответь тихо", "тихим голосом"]
        .iter()
        .any(|k| s.contains(k))
    {
        Some(true)
    } else if ["обычным голосом", "нормальным голосом", "хватит шептать", "не шепчи"]
        .iter()
        .any(|k| s.contains(k))
    {
        Some(false)
    } else {
        None
    }
}

pub fn is_emotion_showcase_text(text: &str) -> bool {
    let s = text.to_lowercase().replace('ё', "е");
    [
        "покажи эмоции",
        "покажи все эмоции",
        "покажи свои эмоции",
        "продемонстрируй эмоции",
        "тест эмоций",
        "сделай все эмоции",
        "какие эмоции ты умеешь",
    ]
    .iter()
    .any(|k| s.contains(k))
}

pub fn is_live_stop_text(text: &str) -> bool {
    let cleaned = normalize_ru_phrase(text);
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let Some(&last) = words.last() else {
        return false;
    };
    matches!(last, "стоп" | "стой" | "хватит" | "замолчи" | "отмена" | "прекрати")
        || (words.len() <= 3 && words.iter().any(|w| matches!(*w, "стоп" | "хватит" | "замолчи")))
}

fn send_voice_level(sock: Option<&UdpSocket>, level: f32) {
    if let Some(s) = sock {
        let msg = format!("level:{:.3}\n", level.clamp(0.0, 1.0));
        let _ = s.send_to(msg.as_bytes(), "127.0.0.1:5055");
    }
}

fn send_eye_udp(sock: Option<&UdpSocket>, eye_cmd: &str) {
    if let Some(s) = sock {
        let msg = format!("{eye_cmd}\n");
        let _ = s.send_to(msg.as_bytes(), "127.0.0.1:5055");
    }
}

fn apply_speaking_emotion(
    emo: &str,
    udp: Option<&UdpSocket>,
    on_light: fn(&[&str]),
    initial: bool,
    showcase_active: &AtomicBool,
) {
    if showcase_active.load(Ordering::SeqCst) {
        return;
    }
    let ring = match emo {
        "happy" => ["ring", "fill", "40", "225", "140"],
        "sad" => ["ring", "fill", "75", "130", "245"],
        "angry" => ["ring", "fill", "245", "75", "75"],
        "surprised" => ["ring", "fill", "255", "190", "40"],
        "love" => ["ring", "fill", "255", "80", "150"],
        "wink" => ["ring", "fill", "0", "215", "235"],
        "cool" => ["ring", "fill", "140", "90", "255"],
        "confused" => ["ring", "fill", "255", "155", "40"],
        _ => ["ring", "fill", "122", "90", "248"],
    };
    on_light(&ring);
    let is_special_static = matches!(emo, "love" | "wink" | "cool" | "confused");
    if initial {
        if is_special_static {
            on_light(&["screen", "eyes", emo]);
        } else {
            let eye = format!("speaking:{emo}");
            on_light(&["screen", "eyes", &eye]);
        }
    } else if is_special_static {
        send_eye_udp(udp, &format!("eyes:{emo}"));
    } else {
        send_eye_udp(udp, &format!("speaking:{emo}"));
    }
}

pub fn spawn_emotion_showcase(
    stop: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
    on_light: fn(&[&str]),
    restore_listening: bool,
) {
    if active.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        info!("starting emotion showcase (8 emotions)");
        let udp = UdpSocket::bind("127.0.0.1:0").ok();
        let steps: &[(&str, [&str; 5], u64)] = &[
            ("happy", ["ring", "fill", "40", "225", "140"], 1200),
            ("love", ["ring", "fill", "255", "80", "150"], 1200),
            ("surprised", ["ring", "fill", "255", "190", "40"], 1200),
            ("wink", ["ring", "fill", "0", "215", "235"], 1100),
            ("cool", ["ring", "fill", "140", "90", "255"], 1100),
            ("angry", ["ring", "fill", "245", "75", "75"], 1200),
            ("sad", ["ring", "fill", "75", "130", "245"], 1300),
            ("confused", ["ring", "fill", "255", "155", "40"], 1200),
        ];
        on_light(&["screen", "eyes", steps[0].0]);
        for (i, &(emo, ref ring, ms)) in steps.iter().enumerate() {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            on_light(ring);
            if i > 0 {
                send_eye_udp(udp.as_ref(), &format!("eyes:{emo}"));
            }
            let deadline = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < deadline {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        active.store(false, Ordering::SeqCst);
        if !stop.load(Ordering::SeqCst) {
            if restore_listening {
                on_light(&["ring", "fill", "0", "210", "130"]);
                send_eye_udp(udp.as_ref(), "eyes:listening");
            } else {
                on_light(&["ring", "off"]);
                on_light(&["screen", "clock"]);
            }
        }
        info!("emotion showcase finished");
    });
}

fn spawn_aplay() -> Option<Child> {
    Command::new("/usr/bin/aplay")
        .args([
            "-q",
            "-D",
            "default",
            "-t",
            "raw",
            "-f",
            "S16_LE",
            "-r",
            "24000",
            "-c",
            "1",
            "--buffer-time=120000",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

fn kill_aplay(aplay: &mut Option<Child>, udp: Option<&UdpSocket>) {
    if let Some(mut child) = aplay.take() {
        let _ = child.kill();
        let _ = child.wait();
    }
    send_voice_level(udp, 0.0);
}

#[allow(clippy::too_many_arguments)]
fn run_audio_player(
    rx: Receiver<PlayCmd>,
    stop: Arc<AtomicBool>,
    speaking: Arc<AtomicBool>,
    tts_speaking: Arc<AtomicBool>,
    whisper_mode: Arc<AtomicBool>,
    shared_emotion: Arc<AtomicU8>,
    showcase_active: Arc<AtomicBool>,
    echo_guard_until_ms: Arc<AtomicU64>,
    on_light: fn(&[&str]),
) {
    let udp = UdpSocket::bind("127.0.0.1:0").ok();
    let mut aplay: Option<Child> = None;
    let mut buf: Vec<u8> = Vec::with_capacity(START_PREBUFFER_BYTES * 4);
    let mut level_delay: VecDeque<f32> = VecDeque::from(vec![0.0; LIP_DELAY_SLICES]);
    let mut flushing = false;
    let mut started = false;
    let mut next_tick: Option<Instant> = None;

    let reset_turn = |buf: &mut Vec<u8>,
                      level_delay: &mut VecDeque<f32>,
                      flushing: &mut bool,
                      started: &mut bool,
                      next_tick: &mut Option<Instant>| {
        buf.clear();
        level_delay.clear();
        for _ in 0..LIP_DELAY_SLICES {
            level_delay.push_back(0.0);
        }
        *flushing = false;
        *started = false;
        *next_tick = None;
    };

    loop {
        if stop.load(Ordering::SeqCst) {
            kill_aplay(&mut aplay, udp.as_ref());
            speaking.store(false, Ordering::SeqCst);
            tts_speaking.store(false, Ordering::SeqCst);
            break;
        }

        let wait = if started && !buf.is_empty() {
            next_tick
                .map(|t| t.saturating_duration_since(Instant::now()))
                .unwrap_or(Duration::from_millis(5))
                .min(Duration::from_millis(20))
        } else {
            Duration::from_millis(20)
        };
        match rx.recv_timeout(wait) {
            Ok(PlayCmd::Pcm(data)) => {
                buf.extend_from_slice(&data);
                loop {
                    match rx.try_recv() {
                        Ok(PlayCmd::Pcm(more)) => buf.extend_from_slice(&more),
                        Ok(PlayCmd::Flush) => flushing = true,
                        Ok(PlayCmd::Interrupt) => {
                            kill_aplay(&mut aplay, udp.as_ref());
                            reset_turn(&mut buf, &mut level_delay, &mut flushing, &mut started, &mut next_tick);
                            speaking.store(false, Ordering::SeqCst);
                            tts_speaking.store(false, Ordering::SeqCst);
                            echo_guard_until_ms.store(now_epoch_ms() + 250, Ordering::SeqCst);
                            break;
                        }
                        Ok(PlayCmd::Stop) | Err(TryRecvError::Disconnected) => {
                            kill_aplay(&mut aplay, udp.as_ref());
                            speaking.store(false, Ordering::SeqCst);
                            tts_speaking.store(false, Ordering::SeqCst);
                            return;
                        }
                        Err(TryRecvError::Empty) => break,
                    }
                }
            }
            Ok(PlayCmd::Flush) => flushing = true,
            Ok(PlayCmd::Interrupt) => {
                kill_aplay(&mut aplay, udp.as_ref());
                reset_turn(&mut buf, &mut level_delay, &mut flushing, &mut started, &mut next_tick);
                speaking.store(false, Ordering::SeqCst);
                tts_speaking.store(false, Ordering::SeqCst);
                echo_guard_until_ms.store(now_epoch_ms() + 250, Ordering::SeqCst);
                continue;
            }
            Ok(PlayCmd::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                kill_aplay(&mut aplay, udp.as_ref());
                speaking.store(false, Ordering::SeqCst);
                tts_speaking.store(false, Ordering::SeqCst);
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }

        if !started && (buf.len() >= START_PREBUFFER_BYTES || (flushing && !buf.is_empty())) {
            started = true;
            speaking.store(true, Ordering::SeqCst);
            tts_speaking.store(true, Ordering::SeqCst);
            let emo = u8_to_emo(shared_emotion.load(Ordering::SeqCst));
            apply_speaking_emotion(emo, udp.as_ref(), on_light, true, &showcase_active);
            aplay = spawn_aplay();
            next_tick = Some(Instant::now());
        }

        if started && !buf.is_empty() && (buf.len() >= SLICE_BYTES || flushing) {
            let now = Instant::now();
            let due = next_tick.unwrap_or(now);
            if now + Duration::from_millis(2) < due {
                continue;
            }
            let take = buf.len().min(SLICE_BYTES) & !1;
            let raw_slice: Vec<u8> = if take > 0 {
                buf.drain(..take).collect()
            } else {
                buf.clear();
                Vec::new()
            };
            if !raw_slice.is_empty() {
                let is_wh = whisper_mode.load(Ordering::Relaxed);
                let mut lvl = lip_sync_level(&raw_slice);
                if is_wh {
                    lvl *= 0.85;
                }
                let out_slice = if is_wh {
                    scale_pcm_s16(&raw_slice, WHISPER_OUT_GAIN)
                } else {
                    raw_slice
                };
                if aplay.is_none() {
                    aplay = spawn_aplay();
                }
                if let Some(c) = aplay.as_mut() {
                    if let Some(w) = c.stdin.as_mut() {
                        if w.write_all(&out_slice).is_err() || w.flush().is_err() {
                            kill_aplay(&mut aplay, udp.as_ref());
                        }
                    }
                }
                level_delay.push_back(lvl);
                let emit_lvl = level_delay.pop_front().unwrap_or(0.0);
                send_voice_level(udp.as_ref(), emit_lvl);
            }
            let step_next = due + Duration::from_millis(40);
            next_tick = if now > step_next + Duration::from_millis(120) {
                Some(now + Duration::from_millis(40))
            } else {
                Some(step_next)
            };
        }

        if flushing && buf.is_empty() {
            if started {
                while let Some(lvl) = level_delay.pop_front() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    send_voice_level(udp.as_ref(), lvl);
                    std::thread::sleep(Duration::from_millis(40));
                }
            }
            if let Some(mut c) = aplay.take() {
                drop(c.stdin.take());
                let deadline = Instant::now() + Duration::from_secs(2);
                while Instant::now() < deadline {
                    if stop.load(Ordering::SeqCst) {
                        let _ = c.kill();
                        let _ = c.wait();
                        break;
                    }
                    match c.try_wait() {
                        Ok(Some(_)) | Err(_) => break,
                        Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                    }
                }
                let _ = c.kill();
                let _ = c.wait();
            }
            send_voice_level(udp.as_ref(), 0.0);
            reset_turn(&mut buf, &mut level_delay, &mut flushing, &mut started, &mut next_tick);
            speaking.store(false, Ordering::SeqCst);
            tts_speaking.store(false, Ordering::SeqCst);
            echo_guard_until_ms.store(now_epoch_ms() + 650, Ordering::SeqCst);
            if !stop.load(Ordering::SeqCst) && !showcase_active.load(Ordering::SeqCst) {
                on_light(&["ring", "fill", "0", "210", "130"]);
                send_eye_udp(udp.as_ref(), "eyes:listening");
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn execute_live_tool(
    name: &str,
    args: &Value,
    deferred_music: &mut Option<DeferredMusicAction>,
    exit_after_turn: &mut bool,
    shared_emotion: &Arc<AtomicU8>,
    showcase_active: &Arc<AtomicBool>,
    stop: &Arc<AtomicBool>,
    sender: &BusSender,
    udp: Option<&UdpSocket>,
    on_light: fn(&[&str]),
) -> String {
    info!(tool = name, %args, "gemini-live executing native tool");
    match name {
        "play_wave" => {
            let mood = args
                .get("mood")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            *deferred_music = Some(DeferredMusicAction::Wave(mood));
            *exit_after_turn = true;
            "ok".to_string()
        }
        "play_music" => {
            let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim();
            if q.is_empty() {
                return "empty query".to_string();
            }
            match resolve_music_search_sync(q) {
                Ok((id, artist, title)) => {
                    *deferred_music = Some(DeferredMusicAction::TrackId(id));
                    *exit_after_turn = true;
                    if artist.is_empty() {
                        format!("found: {title}")
                    } else {
                        format!("found: {artist} - {title}")
                    }
                }
                Err(_) => {
                    *deferred_music = Some(DeferredMusicAction::Search(q.to_string()));
                    *exit_after_turn = true;
                    "not found".to_string()
                }
            }
        }
        "play_likes" => {
            *deferred_music = Some(DeferredMusicAction::Likes);
            *exit_after_turn = true;
            "ok".to_string()
        }
        "play_radio" => {
            let st = args.get("station").and_then(|v| v.as_str()).unwrap_or("").trim();
            *deferred_music = Some(DeferredMusicAction::Radio(st.to_string()));
            *exit_after_turn = true;
            "ok".to_string()
        }
        "music_control" => {
            let act = args
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            match act.as_str() {
                "pause" | "stop" => {
                    pause_all_music_now();
                    *exit_after_turn = true;
                    "paused".to_string()
                }
                "play" | "next" | "prev" => {
                    stop_internet_radio();
                    spawn_detached("/usr/lib/atrios/ymusic", &[act.as_str()]);
                    *exit_after_turn = true;
                    "ok".to_string()
                }
                "like" | "dislike" | "repeat" => {
                    spawn_detached("/usr/lib/atrios/ymusic", &[act.as_str()]);
                    "ok".to_string()
                }
                _ => "unknown action".to_string(),
            }
        }
        "set_volume" => {
            if let Some(p) = args.get("percent").and_then(|v| v.as_i64()) {
                set_volume_pct(p as i32);
                "ok".to_string()
            } else {
                "missing percent".to_string()
            }
        }
        "adjust_volume" => {
            if let Some(d) = args.get("delta").and_then(|v| v.as_i64()) {
                adjust_volume_delta(d as i32);
                "ok".to_string()
            } else {
                "missing delta".to_string()
            }
        }
        "set_timer" => {
            if let Some(s) = args.get("seconds").and_then(|v| v.as_u64()) {
                start_live_timer(s, sender.clone());
                "ok".to_string()
            } else {
                "missing seconds".to_string()
            }
        }
        "cancel_timer" => {
            let _ = std::fs::remove_file("/var/run/atrios/timers.json");
            let _ = std::fs::remove_file("/var/run/atrios/timer_display.json");
            spawn_detached("/usr/lib/atrios/light", &["screen", "timer_off"]);
            "ok".to_string()
        }
        "set_alarm" => {
            if let (Some(h), Some(m)) = (
                args.get("hour").and_then(|v| v.as_i64()),
                args.get("minute").and_then(|v| v.as_i64()),
            ) {
                save_alarm(h, m);
                "ok".to_string()
            } else {
                "missing hour/minute".to_string()
            }
        }
        "cancel_alarms" => {
            let _ = std::fs::write(ALARMS_FILE, "[]");
            "ok".to_string()
        }
        "set_bluetooth" => {
            if let Some(en) = args.get("enabled").and_then(|v| v.as_bool()) {
                control_bluetooth(en);
                "ok".to_string()
            } else {
                "missing enabled".to_string()
            }
        }
        "set_emotion" => {
            let emo = args.get("emotion").and_then(|v| v.as_str()).unwrap_or("default");
            shared_emotion.store(emo_to_u8(emo), Ordering::SeqCst);
            apply_speaking_emotion(emo, udp, on_light, false, showcase_active);
            "ok".to_string()
        }
        "show_emotions" => {
            spawn_emotion_showcase(Arc::clone(stop), Arc::clone(showcase_active), on_light, true);
            "ok".to_string()
        }
        _ => "unknown tool".to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_live_worker(
    initial_text: String,
    initial_whisper: bool,
    speaker_name: Option<String>,
    rx_pcm: Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    speaking: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    tts_speaking: Arc<AtomicBool>,
    sender: BusSender,
    on_light: fn(&[&str]),
) {
    let udp = UdpSocket::bind("127.0.0.1:0").ok();
    let (key, voice, models) = match load_config() {
        Ok(c) => c,
        Err(e) => {
            warn!(%e, "gemini-live config error");
            done.store(true, Ordering::SeqCst);
            return;
        }
    };
    let (mut stream, model, tools_enabled) = match connect_live(&key, &voice, &models, speaker_name.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            warn!(%e, "gemini-live connect failed");
            done.store(true, Ordering::SeqCst);
            return;
        }
    };
    info!(%model, whisper = initial_whisper, tools = tools_enabled, ?speaker_name, "gemini-live session ready (pure Rust)");
    on_light(&["ring", "fill", "0", "210", "130"]);
    on_light(&["screen", "eyes", "listening"]);

    let whisper_mode = Arc::new(AtomicBool::new(initial_whisper));
    let shared_emotion = Arc::new(AtomicU8::new(EMO_DEFAULT));
    let showcase_active = Arc::new(AtomicBool::new(false));
    let echo_guard_until_ms = Arc::new(AtomicU64::new(0));

    let (tx_play, rx_play) = mpsc::channel::<PlayCmd>();
    let p_stop = Arc::clone(&stop);
    let p_sp = Arc::clone(&speaking);
    let p_tts = Arc::clone(&tts_speaking);
    let p_wh = Arc::clone(&whisper_mode);
    let p_emo = Arc::clone(&shared_emotion);
    let p_sc = Arc::clone(&showcase_active);
    let p_eg = Arc::clone(&echo_guard_until_ms);
    let player_handle = std::thread::spawn(move || {
        run_audio_player(rx_play, p_stop, p_sp, p_tts, p_wh, p_emo, p_sc, p_eg, on_light);
    });

    if !initial_text.is_empty() {
        if let Some(wh) = is_whisper_request(&initial_text) {
            whisper_mode.store(wh, Ordering::SeqCst);
        }
        if is_emotion_showcase_text(&initial_text) {
            spawn_emotion_showcase(Arc::clone(&stop), Arc::clone(&showcase_active), on_light, true);
        }
        let msg = json!({
            "clientContent": {
                "turns": [{ "role": "user", "parts": [{ "text": initial_text }] }],
                "turnComplete": true
            }
        });
        if ws_send(&mut stream, 0x1, msg.to_string().as_bytes()).is_err() {
            let _ = tx_play.send(PlayCmd::Stop);
            let _ = player_handle.join();
            done.store(true, Ordering::SeqCst);
            return;
        }
    }

    let mut reader = WsReader::new();
    let mut pcm_acc: Vec<u8> = Vec::with_capacity(4096);
    let mut heard_speech = false;
    let mut silence_chunks = 0u32;
    let mut barge_in_hits = 0u32;
    let mut turn_peak_raw_rms = 0.0f32;
    let mut whisper_locked: Option<bool> = None;
    let mut last_activity = Instant::now();
    let mut current_emotion = "default";
    let mut showcase_triggered_this_turn = false;
    let mut instant_paused_this_turn = false;
    let mut tool_called_this_turn = false;
    let mut deferred_music: Option<DeferredMusicAction> = None;
    let mut exit_after_turn = false;
    let mut in_tx = String::new();
    let mut out_tx = String::new();

    while !stop.load(Ordering::SeqCst) {
        for _ in 0..4 {
            match rx_pcm.try_recv() {
                Ok(data) => {
                    pcm_acc.extend_from_slice(&data);
                    while pcm_acc.len() >= 2048 {
                        let chunk: Vec<u8> = pcm_acc.drain(..2048).collect();
                        if speaking.load(Ordering::SeqCst)
                            || now_epoch_ms() < echo_guard_until_ms.load(Ordering::SeqCst)
                        {
                            if speaking.load(Ordering::SeqCst) && chunk_rms(&chunk) > 0.16 {
                                barge_in_hits += 1;
                                if barge_in_hits >= 6 {
                                    barge_in_hits = 0;
                                    info!("gemini-live smart barge-in triggered");
                                    let _ = tx_play.send(PlayCmd::Interrupt);
                                    last_activity = Instant::now();
                                }
                            } else {
                                barge_in_hits = 0;
                            }
                            heard_speech = false;
                            silence_chunks = 0;
                            turn_peak_raw_rms = 0.0;
                            continue;
                        }
                        barge_in_hits = 0;
                        let is_wh = whisper_mode.load(Ordering::Relaxed);
                        let raw_rms = chunk_rms(&chunk);
                        let speech_thr = if is_wh { 0.005 } else { 0.014 };
                        if raw_rms > speech_thr {
                            last_activity = Instant::now();
                            heard_speech = true;
                            silence_chunks = 0;
                            if raw_rms > turn_peak_raw_rms {
                                turn_peak_raw_rms = raw_rms;
                            }
                        } else if heard_speech {
                            silence_chunks += 1;
                        }
                        let tx_chunk = if is_wh {
                            boost_whisper_mic_chunk(&chunk)
                        } else {
                            chunk
                        };
                        let b64 = base64::engine::general_purpose::STANDARD.encode(&tx_chunk);
                        let msg = json!({
                            "realtimeInput": {
                                "audio": {
                                    "mimeType": "audio/pcm;rate=16000",
                                    "data": b64
                                }
                            }
                        });
                        if ws_send(&mut stream, 0x1, msg.to_string().as_bytes()).is_err() {
                            stop.store(true, Ordering::SeqCst);
                            break;
                        }
                        if heard_speech && silence_chunks >= 15 {
                            heard_speech = false;
                            silence_chunks = 0;
                            if whisper_locked.is_none() {
                                let prev_wh = whisper_mode.load(Ordering::Relaxed);
                                let next_wh = if turn_peak_raw_rms >= 0.026 {
                                    false
                                } else if turn_peak_raw_rms < 0.020 {
                                    true
                                } else {
                                    prev_wh
                                };
                                if next_wh != prev_wh {
                                    whisper_mode.store(next_wh, Ordering::SeqCst);
                                    info!(whisper = next_wh, turn_peak_raw_rms, "gemini-live auto whisper update");
                                }
                            }
                            turn_peak_raw_rms = 0.0;
                            let end_msg = json!({ "realtimeInput": { "audioStreamEnd": true } });
                            let _ = ws_send(&mut stream, 0x1, end_msg.to_string().as_bytes());
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    stop.store(true, Ordering::SeqCst);
                    break;
                }
            }
        }
        if stop.load(Ordering::SeqCst) {
            break;
        }
        if !speaking.load(Ordering::SeqCst)
            && !showcase_active.load(Ordering::SeqCst)
            && last_activity.elapsed() > Duration::from_secs(25)
        {
            info!("gemini-live idle timeout");
            break;
        }
        let frame = match reader.poll_frame(&mut stream) {
            Ok(Some(f)) => f,
            Ok(None) => continue,
            Err(e) => {
                warn!(%e, "gemini-live ws read ended");
                break;
            }
        };
        let (op, payload) = frame;
        if op == 0x8 {
            info!("gemini-live ws closed by server");
            break;
        }
        if op == 0x9 {
            let _ = ws_send(&mut stream, 0xA, &payload);
            continue;
        }
        if op != 0x1 && op != 0x2 {
            continue;
        }
        let Ok(obj) = serde_json::from_slice::<Value>(&payload) else {
            continue;
        };

        // Handle native Gemini Live tool calls immediately
        if let Some(calls) = obj
            .get("toolCall")
            .and_then(|x| x.get("functionCalls"))
            .and_then(|x| x.as_array())
        {
            let mut responses = Vec::with_capacity(calls.len());
            for call in calls {
                let id = call.get("id").and_then(|x| x.as_str()).unwrap_or("");
                let name = call.get("name").and_then(|x| x.as_str()).unwrap_or("");
                let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
                tool_called_this_turn = true;
                let res = execute_live_tool(
                    name,
                    &args,
                    &mut deferred_music,
                    &mut exit_after_turn,
                    &shared_emotion,
                    &showcase_active,
                    &stop,
                    &sender,
                    udp.as_ref(),
                    on_light,
                );
                responses.push(json!({
                    "id": id,
                    "name": name,
                    "response": { "result": res }
                }));
            }
            let resp_msg = json!({ "toolResponse": { "functionResponses": responses } });
            if ws_send(&mut stream, 0x1, resp_msg.to_string().as_bytes()).is_err() {
                break;
            }
            last_activity = Instant::now();
            continue;
        }

        let Some(sc) = obj.get("serverContent") else {
            continue;
        };
        if let Some(t) = sc
            .get("inputTranscription")
            .and_then(|x| x.get("text"))
            .and_then(|x| x.as_str())
        {
            in_tx.push_str(t);
            if is_live_stop_text(&in_tx) {
                info!(%in_tx, "gemini-live stop word via transcription");
                break;
            }
            if !instant_paused_this_turn && is_instant_music_pause(&in_tx) {
                instant_paused_this_turn = true;
                pause_all_music_now();
                exit_after_turn = true;
                info!(%in_tx, "gemini-live instant music pause");
            }
            if let Some(wh) = is_whisper_request(&in_tx) {
                whisper_locked = Some(wh);
                if whisper_mode.swap(wh, Ordering::SeqCst) != wh {
                    info!(whisper = wh, %in_tx, "gemini-live whisper mode locked by phrase");
                }
            }
            if !showcase_triggered_this_turn && is_emotion_showcase_text(&in_tx) {
                showcase_triggered_this_turn = true;
                spawn_emotion_showcase(
                    Arc::clone(&stop),
                    Arc::clone(&showcase_active),
                    on_light,
                    true,
                );
            }
        }
        if let Some(t) = sc
            .get("outputTranscription")
            .and_then(|x| x.get("text"))
            .and_then(|x| x.as_str())
        {
            out_tx.push_str(t);
            let emo = detect_emotion(&out_tx);
            if emo != current_emotion {
                info!(from = current_emotion, to = emo, "gemini-live emotion switch");
                current_emotion = emo;
                shared_emotion.store(emo_to_u8(emo), Ordering::SeqCst);
                if speaking.load(Ordering::SeqCst) {
                    apply_speaking_emotion(
                        current_emotion,
                        udp.as_ref(),
                        on_light,
                        false,
                        &showcase_active,
                    );
                }
            }
        }
        if sc.get("interrupted").and_then(|x| x.as_bool()).unwrap_or(false) {
            let _ = tx_play.send(PlayCmd::Interrupt);
            current_emotion = "default";
            shared_emotion.store(EMO_DEFAULT, Ordering::SeqCst);
            showcase_triggered_this_turn = false;
            instant_paused_this_turn = false;
            tool_called_this_turn = false;
            deferred_music = None;
            exit_after_turn = false;
            last_activity = Instant::now();
            info!(%in_tx, "gemini-live interrupted");
            in_tx.clear();
            out_tx.clear();
            if !showcase_active.load(Ordering::SeqCst) {
                on_light(&["ring", "fill", "0", "210", "130"]);
                send_eye_udp(udp.as_ref(), "eyes:listening");
            }
            continue;
        }
        if let Some(parts) = sc
            .get("modelTurn")
            .and_then(|x| x.get("parts"))
            .and_then(|x| x.as_array())
        {
            for part in parts {
                let Some(b64) = part
                    .get("inlineData")
                    .and_then(|x| x.get("data"))
                    .and_then(|x| x.as_str())
                else {
                    continue;
                };
                if let Ok(pcm) = base64::engine::general_purpose::STANDARD.decode(b64) {
                    let _ = tx_play.send(PlayCmd::Pcm(pcm));
                    last_activity = Instant::now();
                }
            }
        }
        if sc.get("turnComplete").and_then(|x| x.as_bool()).unwrap_or(false) {
            // Deterministic fallback if model answered without calling a native tool
            if !tool_called_this_turn && deferred_music.is_none() {
                if let Some(seed) = match_my_wave(&in_tx) {
                    deferred_music = Some(DeferredMusicAction::Wave(seed.map(str::to_string)));
                    exit_after_turn = true;
                } else if let Some(q) = match_music_search(&in_tx) {
                    deferred_music = Some(DeferredMusicAction::Search(q));
                    exit_after_turn = true;
                }
            }
            let _ = tx_play.send(PlayCmd::Flush);
            last_activity = Instant::now();
            info!(
                %in_tx,
                %out_tx,
                emo = current_emotion,
                whisper = whisper_mode.load(Ordering::Relaxed),
                tool_called = tool_called_this_turn,
                exit_after_turn,
                "gemini-live turnComplete"
            );
            current_emotion = "default";
            shared_emotion.store(EMO_DEFAULT, Ordering::SeqCst);
            showcase_triggered_this_turn = false;
            instant_paused_this_turn = false;
            tool_called_this_turn = false;
            in_tx.clear();
            out_tx.clear();

            if exit_after_turn {
                let pending = deferred_music.take();
                std::thread::sleep(Duration::from_millis(350));
                let drain_deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < drain_deadline && !stop.load(Ordering::SeqCst) {
                    if !speaking.load(Ordering::SeqCst) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(30));
                }
                if !stop.load(Ordering::SeqCst) {
                    if let Some(action) = pending {
                        match action {
                            DeferredMusicAction::Wave(seed) => spawn_my_wave(seed.as_deref()),
                            DeferredMusicAction::TrackId(id) => spawn_music_track_id(&id),
                            DeferredMusicAction::Search(q) => spawn_music_search(&q),
                            DeferredMusicAction::Likes => spawn_music_likes(),
                            DeferredMusicAction::Radio(st) => spawn_radio_station(&st),
                        }
                    }
                }
                info!("gemini-live exiting cleanly after action confirmation");
                break;
            }
        }
    }

    let _ = tx_play.send(PlayCmd::Stop);
    let _ = player_handle.join();
    let _ = ws_send(&mut stream, 0x8, &[]);
    speaking.store(false, Ordering::SeqCst);
    tts_speaking.store(false, Ordering::SeqCst);
    done.store(true, Ordering::SeqCst);
    info!("gemini-live worker exited cleanly");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emotions_and_stop_words_work() {
        assert_eq!(detect_emotion("Отлично, я очень рада!"), "happy");
        assert_eq!(
            detect_emotion("Всё просто замечательно! Готова болтать и помогать тебе во всём."),
            "happy"
        );
        assert_eq!(
            detect_emotion("Мне очень грустно это слышать. Надеюсь, я смогу изменить твое мнение в лучшую сторону."),
            "sad"
        );
        assert_eq!(
            detect_emotion("Я умею искренне радоваться вашим успехам, сопереживать в грустные моменты и даже слегка озорничать, когда у нас отличное настроение."),
            "happy"
        );
        assert_eq!(
            detect_emotion("Я умею искренне радоваться вашим успехам, сопереживать в грустные моменты"),
            "default"
        );
        assert_eq!(detect_emotion("Мне очень жаль, прости."), "sad");
        assert_eq!(detect_emotion("Так нельзя делать!"), "angry");
        assert_eq!(detect_emotion("Ого, ничего себе!"), "surprised");
        assert_eq!(detect_emotion("Тебе не грустно?"), "default");
        assert_eq!(detect_emotion("Сегодня вторник."), "default");
        assert!(is_live_stop_text("Стоп."));
        assert!(is_live_stop_text("Атри, хватит!"));
        assert!(!is_live_stop_text("Расскажи про стоп-сигналы в машине"));
        assert!(is_emotion_showcase_text("Покажи все эмоции"));
        assert!(is_emotion_showcase_text("Атри, покажи эмоции!"));
        assert_eq!(is_whisper_request("Скажи шёпотом"), Some(true));
        assert_eq!(is_whisper_request("Говори обычным голосом"), Some(false));
        assert_eq!(is_whisper_request("Какая погода"), None);
        assert_eq!(match_my_wave("Включи мою волну."), Some(None));
        assert_eq!(match_my_wave("Включи мою волну спокойную"), Some(Some("mood:calm")));
        assert_eq!(match_my_wave("Какая погода?"), None);
        assert_eq!(
            match_music_search("Включи песню Дмитрий Маликов!"),
            Some("дмитрий маликов".into())
        );
        assert_eq!(
            match_music_search("Включи Дмитрия Маликова"),
            Some("дмитрия маликова".into())
        );
        assert_eq!(match_music_search("Включи свет"), None);
        assert_eq!(match_music_search("Включи мою волну"), None);
        assert!(is_instant_music_pause("Выключи музыку"));
        assert!(is_instant_music_pause("выключай"));
        assert!(is_instant_music_pause("поставь на паузу"));
        assert!(!is_instant_music_pause("Включи музыку"));
        assert!(is_direct_local_command("выключи музыку"));
        assert!(is_direct_local_command("включи Дмитрия Маликова"));
        assert!(is_direct_local_command("громкость 50"));
        assert!(!is_direct_local_command("какой город в Турции самый красивый"));
    }

    #[test]
    fn lip_sync_scales_and_gates_silence() {
        let silence = vec![0u8; 1920];
        assert_eq!(lip_sync_level(&silence), 0.0);
        let mut loud = Vec::with_capacity(1920);
        for i in 0..960 {
            let v: i16 = if i % 2 == 0 { 4000 } else { -4000 };
            loud.extend_from_slice(&v.to_le_bytes());
        }
        assert!(lip_sync_level(&loud) > 0.9);
    }

    #[test]
    fn ws_frame_masking_header_is_valid() {
        let f = build_ws_frame(0x1, b"hello");
        assert_eq!(f[0], 0x81);
        assert_eq!(f[1], 0x80 | 5);
        assert_eq!(f.len(), 2 + 4 + 5);
    }
}
