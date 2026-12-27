use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixDatagram;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use crate::sys::kill;
use crate::ymusic::{now_unix_ms, SIGCONT_NUM, SIGSTOP_NUM};

// --- Audio Decoder & Playback Pipeline ---
pub(crate) fn bin_exists(name: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {name} >/dev/null 2>&1")])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

static MP3_RAM_CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::VecDeque<(String, Vec<u8>)>>> = std::sync::OnceLock::new();

pub(crate) fn mp3_cache_get(track_id: &str) -> Option<Vec<u8>> {
    if track_id.is_empty() { return None; }
    let c = MP3_RAM_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::VecDeque::new()));
    let g = c.lock().ok()?;
    g.iter().find(|(id, _)| id == track_id).map(|(_, b)| b.clone())
}

const MP3_CACHE_LIMIT: usize = 18 * 1024 * 1024;

pub(crate) fn mp3_cache_put(track_id: String, data: Vec<u8>) -> bool {
    if track_id.is_empty() || data.len() > MP3_CACHE_LIMIT || first_mp3_frame(&data).is_none() {
        return false;
    }
    let c = MP3_RAM_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::VecDeque::new()));
    if let Ok(mut g) = c.lock() {
        g.retain(|(id, _)| id != &track_id);
        while g.len() >= 20 {
            g.pop_front();
        }
        g.push_back((track_id, data));
        return true;
    }
    false
}

const MP3DEC_CTRL_SOCK: &str = "/var/run/atrios/mp3dec_ctrl.sock";

struct PersistentMp3Daemon {
    stdin: Arc<std::sync::Mutex<ChildStdin>>,
    ready_gen: Arc<AtomicU32>,
    eos_gen: Arc<AtomicU32>,
    alive: Arc<AtomicBool>,
    started_at_ms: Arc<AtomicU64>,
    _child: Child,
}

static PERSISTENT_MP3: std::sync::OnceLock<std::sync::Mutex<Option<PersistentMp3Daemon>>> =
    std::sync::OnceLock::new();
static NEXT_MP3_GEN: AtomicU32 = AtomicU32::new(1);
pub(crate) static PENDING_FADE_IN: AtomicBool = AtomicBool::new(false);
pub(crate) static FADE_OUT_FOR_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) fn send_mp3dec_ctrl(cmd: &str) {
    if let Ok(sock) = UnixDatagram::unbound() {
        let _ = sock.send_to(cmd.as_bytes(), MP3DEC_CTRL_SOCK);
    }
}

fn ensure_persistent_mp3_daemon() -> Result<(Arc<std::sync::Mutex<ChildStdin>>, Arc<AtomicU32>, Arc<AtomicU32>, Arc<AtomicBool>, Arc<AtomicU64>), String> {
    let slot = PERSISTENT_MP3.get_or_init(|| std::sync::Mutex::new(None));
    let mut guard = slot.lock().unwrap();
    if let Some(ref d) = *guard {
        if d.alive.load(Ordering::Acquire) {
            return Ok((
                d.stdin.clone(),
                d.ready_gen.clone(),
                d.eos_gen.clone(),
                d.alive.clone(),
                d.started_at_ms.clone(),
            ));
        }
    }
    let _ = fs::remove_file(MP3DEC_CTRL_SOCK);
    let mut child = Command::new("atri-mp3dec")
        .args(["--alsa-daemon", MP3DEC_CTRL_SOCK])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("atri-mp3dec --alsa-daemon spawn failed: {e}"))?;
    let stdin = Arc::new(std::sync::Mutex::new(
        child.stdin.take().ok_or("Missing daemon stdin")?,
    ));
    let stdout = child.stdout.take().ok_or("Missing daemon stdout")?;
    let ready_gen = Arc::new(AtomicU32::new(0));
    let eos_gen = Arc::new(AtomicU32::new(0));
    let alive = Arc::new(AtomicBool::new(true));
    let started_at_ms = Arc::new(AtomicU64::new(0));

    let (boot_tx, boot_rx) = mpsc::channel::<bool>();
    let r_ready = ready_gen.clone();
    let r_eos = eos_gen.clone();
    let r_alive = alive.clone();
    let r_started = started_at_ms.clone();
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let mut booted = false;
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let s = line.trim();
                    if s == "STARTED" && !booted {
                        booted = true;
                        let _ = boot_tx.send(true);
                    } else if let Some(rest) = s.strip_prefix("READY ") {
                        if let Ok(g) = rest.parse::<u32>() {
                            r_ready.store(g, Ordering::Release);
                            let t0 = r_started.load(Ordering::Acquire) as i64;
                            let dt = if t0 > 0 { (now_unix_ms() - t0).max(0) } else { 0 };
                            println!("[ymusic] PCM ready after {dt} ms (persistent ALSA, gen={g})");
                        }
                    } else if let Some(rest) = s.strip_prefix("EOS ") {
                        if let Ok(g) = rest.parse::<u32>() {
                            r_eos.store(g, Ordering::Release);
                        }
                    }
                }
            }
        }
        if !booted {
            let _ = boot_tx.send(false);
        }
        r_alive.store(false, Ordering::Release);
    });

    match boot_rx.recv_timeout(Duration::from_millis(1500)) {
        Ok(true) => {
            let res = (
                stdin.clone(),
                ready_gen.clone(),
                eos_gen.clone(),
                alive.clone(),
                started_at_ms.clone(),
            );
            *guard = Some(PersistentMp3Daemon {
                stdin,
                ready_gen,
                eos_gen,
                alive,
                started_at_ms,
                _child: child,
            });
            println!("[ymusic] Persistent ALSA audio daemon started");
            Ok(res)
        }
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            Err("atri-mp3dec --alsa-daemon did not report STARTED".into())
        }
    }
}

enum NativeAudioWriter {
    Persistent {
        gen: u32,
        stdin: Arc<std::sync::Mutex<ChildStdin>>,
        cancel: Arc<AtomicBool>,
    },
    Legacy(ChildStdin),
}

impl NativeAudioWriter {
    fn write_chunk(&mut self, data: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Legacy(stdin) => stdin.write_all(data),
            Self::Persistent { gen, stdin, cancel } => {
                for slice in data.chunks(8192) {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::Interrupted,
                            "cancelled",
                        ));
                    }
                    let mut hdr = [0u8; 9];
                    hdr[0] = 1; // PKT_OP_DATA
                    hdr[1..5].copy_from_slice(&gen.to_le_bytes());
                    hdr[5..9].copy_from_slice(&(slice.len() as u32).to_le_bytes());
                    let mut guard = stdin.lock().unwrap();
                    guard.write_all(&hdr)?;
                    guard.write_all(slice)?;
                }
                Ok(())
            }
        }
    }

    fn finish(self) {
        if let Self::Persistent { gen, stdin, cancel } = self {
            if !cancel.load(Ordering::Relaxed) {
                let mut hdr = [0u8; 9];
                hdr[0] = 4; // PKT_OP_EOS
                hdr[1..5].copy_from_slice(&gen.to_le_bytes());
                if let Ok(mut guard) = stdin.lock() {
                    let _ = guard.write_all(&hdr);
                    let _ = guard.flush();
                }
            }
        }
    }
}

enum PipelineBackend {
    Persistent {
        gen: u32,
        ready_gen: Arc<AtomicU32>,
        eos_gen: Arc<AtomicU32>,
        alive: Arc<AtomicBool>,
    },
    Legacy {
        decoder: Child,
        sink: Option<Child>,
        ready: Option<Arc<AtomicBool>>,
    },
}

pub(crate) struct ActivePipeline {
    backend: PipelineBackend,
    pub(crate) paused: bool,
    started_at: std::time::Instant,
    cancel: Option<Arc<AtomicBool>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Mp3Frame {
    pub(crate) len: usize,
    rate: u64,
    samples: u64,
}

pub(crate) fn mp3_frame(hdr: &[u8]) -> Option<Mp3Frame> {
    if hdr.len() < 4 || hdr[0] != 0xFF || (hdr[1] & 0xE0) != 0xE0 {
        return None;
    }
    let ver_id = (hdr[1] >> 3) & 0x03; // 3=MPEG1, 2=MPEG2, 0=MPEG2.5
    let layer = (hdr[1] >> 1) & 0x03;  // 1=Layer III
    if ver_id == 1 || layer != 1 {
        return None;
    }
    let br_idx = ((hdr[2] >> 4) & 0x0F) as usize;
    let sr_idx = ((hdr[2] >> 2) & 0x03) as usize;
    let pad = ((hdr[2] >> 1) & 0x01) as usize;
    if br_idx == 0 || br_idx == 15 || sr_idx == 3 {
        return None;
    }
    let bitrates_v1: [usize; 16] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0];
    let bitrates_v2: [usize; 16] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0];
    let bitrate = if ver_id == 3 { bitrates_v1[br_idx] } else { bitrates_v2[br_idx] } * 1000;
    let sr = match (ver_id, sr_idx) {
        (3, 0) => 44100, (3, 1) => 48000, (3, 2) => 32000,
        (2, 0) => 22050, (2, 1) => 24000, (2, 2) => 16000,
        (0, 0) => 11025, (0, 1) => 12000, (0, 2) => 8000,
        _ => return None,
    };
    let coeff = if ver_id == 3 { 144 } else { 72 };
    let flen = coeff * bitrate / sr + pad;
    (24..=2880).contains(&flen).then_some(Mp3Frame {
        len: flen,
        rate: sr as u64,
        samples: if ver_id == 3 { 1152 } else { 576 },
    })
}

pub(crate) fn first_mp3_frame(bytes: &[u8]) -> Option<(usize, Mp3Frame)> {
    let start = id3v2_header_len(bytes);
    // Valid files normally sync at the tag boundary. Bound the fallback scan
    // for broken downloads and responses in a different codec.
    for i in start..bytes.len().saturating_sub(4).min(start.saturating_add(64 * 1024)) {
        let Some(frame) = mp3_frame(&bytes[i..]) else { continue };
        let Some(next) = bytes.get(i + frame.len..).and_then(mp3_frame) else { continue };
        if next.rate == frame.rate && next.samples == frame.samples {
            return Some((i, frame));
        }
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Mp3SeekPoint {
    pub(crate) byte_offset: usize,
    pub(crate) skip_samples: u64,
    pub(crate) position_ms: i64,
}

pub(crate) fn mp3_seek_point(bytes: &[u8], target_ms: i64) -> Option<Mp3SeekPoint> {
    const PREROLL_FRAMES: usize = 12;
    let (mut offset, first) = first_mp3_frame(bytes)?;
    let target_samples = (target_ms.max(0) as u64).saturating_mul(first.rate) / 1000;
    let mut last_offsets = [(0, 0); PREROLL_FRAMES];
    let (mut index, mut elapsed) = (0usize, 0u64);
    while let Some(frame) = mp3_frame(&bytes[offset..]) {
        if frame.rate != first.rate || frame.samples != first.samples || frame.len > bytes.len() - offset {
            break;
        }
        let next = offset + frame.len;
        let has_next = mp3_frame(&bytes[next..]).is_some_and(|h| {
            h.rate == first.rate && h.samples == first.samples && h.len <= bytes.len() - next
        });
        if target_samples < elapsed + frame.samples || !has_next {
            let (byte_offset, preroll_samples) = if index == 0 {
                (offset, 0)
            } else {
                last_offsets[index.saturating_sub(PREROLL_FRAMES) % PREROLL_FRAMES]
            };
            let requested = target_samples.min(elapsed + frame.samples - 1);
            return Some(Mp3SeekPoint {
                byte_offset,
                skip_samples: requested - preroll_samples,
                position_ms: (requested * 1000 / first.rate) as i64,
            });
        }
        last_offsets[index % PREROLL_FRAMES] = (offset, elapsed);
        index += 1;
        offset = next;
        elapsed += frame.samples;
    }
    None
}

fn id3v2_header_len(bytes: &[u8]) -> usize {
    if bytes.len() >= 10 && &bytes[0..3] == b"ID3" {
        let sz = (((bytes[6] & 0x7F) as usize) << 21)
            | (((bytes[7] & 0x7F) as usize) << 14)
            | (((bytes[8] & 0x7F) as usize) << 7)
            | ((bytes[9] & 0x7F) as usize);
        let footer = if bytes[3] == 4 && bytes[5] & 0x10 != 0 { 10 } else { 0 };
        (10 + sz + footer).min(bytes.len())
    } else {
        0
    }
}


impl ActivePipeline {
    fn spawn_native_compat(skip_samples: u64) -> Result<(Self, NativeAudioWriter), String> {
        let fade_in = PENDING_FADE_IN.swap(false, Ordering::SeqCst);
        Self::spawn_native(skip_samples, fade_in)
    }

    fn spawn_native(skip_samples: u64, fade_in: bool) -> Result<(Self, NativeAudioWriter), String> {
        if let Ok((stdin, ready_gen, eos_gen, alive, started_at_ms)) = ensure_persistent_mp3_daemon() {
            let gen = NEXT_MP3_GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1).max(1);
            let cancel = Arc::new(AtomicBool::new(false));
            started_at_ms.store(now_unix_ms().max(0) as u64, Ordering::Release);
            if fade_in {
                send_mp3dec_ctrl(&format!("RESET_FADE {gen} {skip_samples}"));
            } else {
                send_mp3dec_ctrl(&format!("RESET {gen} {skip_samples}"));
            }
            let pipe = Self {
                backend: PipelineBackend::Persistent { gen, ready_gen, eos_gen, alive },
                paused: false,
                started_at: std::time::Instant::now(),
                cancel: Some(cancel.clone()),
            };
            let writer = NativeAudioWriter::Persistent { gen, stdin, cancel };
            return Ok((pipe, writer));
        }

        let mut dec_cmd = Command::new("atri-mp3dec");
        if skip_samples > 0 {
            dec_cmd.args(["--skip-samples", &skip_samples.to_string()]);
        }
        let mut decoder = dec_cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("atri-mp3dec spawn failed: {e}"))?;
        let dec_in = decoder.stdin.take().ok_or("Missing atri-mp3dec stdin")?;
        let mut dec_out = decoder.stdout.take().ok_or("Missing atri-mp3dec stdout")?;
        let mut sink = Command::new("aplay")
            .args(["-q", "-B", "36000", "-F", "9000", "-t", "raw", "-f", "S16_LE", "-r", "44100", "-c", "2"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                let _ = decoder.kill();
                let _ = decoder.wait();
                format!("aplay spawn failed: {e}")
            })?;
        let mut sink_in = sink.stdin.take().ok_or("Missing aplay stdin")?;
        let ready = Arc::new(AtomicBool::new(false));
        let started_at = std::time::Instant::now();
        let signal = ready.clone();
        thread::spawn(move || {
            let mut pcm = [0u8; 2048];
            loop {
                let count = match dec_out.read(&mut pcm) {
                    Ok(0) => break,
                    Ok(count) => count,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                };
                if sink_in.write_all(&pcm[..count]).is_err() {
                    break;
                }
                if !signal.swap(true, Ordering::Release) {
                    println!("[ymusic] PCM ready after {} ms", started_at.elapsed().as_millis());
                }
            }
        });
        Ok((Self {
            backend: PipelineBackend::Legacy { decoder, sink: Some(sink), ready: Some(ready) },
            paused: false,
            started_at,
            cancel: Some(Arc::new(AtomicBool::new(false))),
        }, NativeAudioWriter::Legacy(dec_in)))
    }

    pub(crate) fn spawn_from_ram(bytes: Vec<u8>) -> Result<Self, String> {
        let point = mp3_seek_point(&bytes, 0).ok_or("Cached audio is not a valid MP3")?;
        Self::spawn_from_ram_at(bytes, point)
    }

    pub(crate) fn spawn_from_ram_at(bytes: Vec<u8>, point: Mp3SeekPoint) -> Result<Self, String> {
        let (pipe, mut dec_in) = Self::spawn_native_compat(point.skip_samples)?;
        thread::spawn(move || {
            if dec_in.write_chunk(&bytes[point.byte_offset..]).is_ok() {
                dec_in.finish();
            }
        });
        Ok(pipe)
    }

    pub(crate) fn spawn_with_cache(track_id: &str, url: &str) -> Result<Self, String> {
        if let Some(cached) = mp3_cache_get(track_id) {
            return Self::spawn_from_ram(cached);
        }
        Self::spawn_inner(track_id, url)
    }

    /// Quasar souphttpsrc-style HTTP Range streaming seek: streams directly from
    /// `Range: bytes=<offset>-` into atri-mp3dec (minimp3 auto-syncs to the next frame)
    /// so seeking uncached tracks or long podcasts (>18MB) starts in ~150ms!
    pub(crate) fn spawn_range_stream(url: &str, byte_offset: usize) -> Result<Self, String> {
        if !bin_exists("atri-mp3dec") {
            return Err("Range seek requires atri-mp3dec".into());
        }
        let (pipe, mut dec_in) = Self::spawn_native_compat(0)?;
        let cancel = pipe.cancel.as_ref().expect("native pipeline cancellation").clone();
        let stream_url = url.to_string();
        let shared = Arc::new((
            std::sync::Mutex::new((std::collections::VecDeque::<Vec<u8>>::new(), false)),
            std::sync::Condvar::new(),
        ));
        let prod_s = shared.clone();
        let producer_cancel = cancel.clone();
        thread::spawn(move || {
            let cancelled = || producer_cancel.load(Ordering::Relaxed);
            for attempt in 0..2 {
                let mut received = 0usize;
                let off = if attempt == 0 { byte_offset } else { byte_offset.saturating_sub(65536) };
                let range_hdr = format!("bytes={off}-");
                let headers = [("Range", range_hdr.as_str())];
                let res = crate::https::request_stream(
                    &stream_url,
                    None,
                    &headers,
                    None,
                    12,
                    64 * 1024 * 1024,
                    Some(&cancelled),
                    |chunk| {
                        if cancelled() {
                            return Err("Range seek cancelled".into());
                        }
                        received += chunk.len();
                        let (lock, cv) = &*prod_s;
                        lock.lock().unwrap().0.push_back(chunk.to_vec());
                        cv.notify_one();
                        Ok(())
                    },
                );
                if res.is_ok() && received > 0 {
                    break;
                }
                if cancelled() || received > 0 || attempt == 1 {
                    if let Err(e) = res {
                        if !cancelled() {
                            eprintln!("[ymusic] Range stream failed (off={off}): {e}");
                        }
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(80));
            }
            let (lock, cv) = &*prod_s;
            lock.lock().unwrap().1 = true;
            cv.notify_one();
        });
        thread::spawn(move || {
            let (lock, cv) = &*shared;
            loop {
                let next = {
                    let mut queue = lock.lock().unwrap();
                    while queue.0.is_empty() && !queue.1 {
                        queue = cv.wait(queue).unwrap();
                    }
                    queue.0.pop_front()
                };
                let Some(bytes) = next else { break };
                if cancel.load(Ordering::Relaxed) || dec_in.write_chunk(&bytes).is_err() {
                    cancel.store(true, Ordering::Relaxed);
                    break;
                }
            }
            dec_in.finish();
        });
        Ok(pipe)
    }

    fn spawn_inner(track_id: &str, url: &str) -> Result<Self, String> {
        if bin_exists("ffmpeg") {
            let mut dec = Command::new("ffmpeg")
                .args([
                    "-nostdin",
                    "-loglevel",
                    "error",
                    "-reconnect",
                    "1",
                    "-reconnect_streamed",
                    "1",
                    "-reconnect_delay_max",
                    "5",
                    "-i",
                    url,
                    "-f",
                    "s16le",
                    "-ar",
                    "48000",
                    "-ac",
                    "2",
                    "pipe:1",
                ])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("ffmpeg spawn failed: {e}"))?;
            let dec_out = dec.stdout.take().ok_or("Missing ffmpeg stdout")?;
            let sink = Command::new("aplay")
                .args(["-q", "-t", "raw", "-f", "S16_LE", "-r", "48000", "-c", "2"])
                .stdin(Stdio::from(dec_out))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| {
                    let _ = dec.kill();
                    let _ = dec.wait();
                    format!("aplay spawn failed: {e}")
                })?;
            return Ok(Self { backend: PipelineBackend::Legacy { decoder: dec, sink: Some(sink), ready: None }, paused: false, started_at: std::time::Instant::now(), cancel: None });
        }
        if bin_exists("mpg123") {
            let mut dec = Command::new("mpg123")
                .args(["-q", "-s", url])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("mpg123 spawn failed: {e}"))?;
            let dec_out = dec.stdout.take().ok_or("Missing mpg123 stdout")?;
            let sink = Command::new("aplay")
                .args(["-q", "-B", "100000", "-F", "25000", "-t", "raw", "-f", "S16_LE", "-r", "44100", "-c", "2"])
                .stdin(Stdio::from(dec_out))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| {
                    let _ = dec.kill();
                    let _ = dec.wait();
                    format!("aplay spawn failed: {e}")
                })?;
            return Ok(Self { backend: PipelineBackend::Legacy { decoder: dec, sink: Some(sink), ready: None }, paused: false, started_at: std::time::Instant::now(), cancel: None });
        }
        if bin_exists("gst-launch-1.0") {
            let dec = Command::new("gst-launch-1.0")
                .args(["-q", "playbin", &format!("uri={url}")])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("gst-launch-1.0 spawn failed: {e}"))?;
            return Ok(Self { backend: PipelineBackend::Legacy { decoder: dec, sink: None, ready: None }, paused: false, started_at: std::time::Instant::now(), cancel: None });
        }
        if bin_exists("madplay") && bin_exists("curl") {
            let dec = Command::new("sh")
                .args([
                    "-c",
                    "curl -fsSL \"$1\" | madplay -q -o raw:- - | aplay -q -t raw -f S16_LE -r 44100 -c 2",
                    "sh",
                    url,
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("madplay pipeline failed: {e}"))?;
            return Ok(Self { backend: PipelineBackend::Legacy { decoder: dec, sink: None, ready: None }, paused: false, started_at: std::time::Instant::now(), cancel: None });
        }
        if bin_exists("atri-mp3dec") {
            let (pipe, mut dec_in) = Self::spawn_native_compat(0)?;
            let cancel = pipe.cancel.as_ref().expect("native pipeline cancellation").clone();
            let stream_url = url.to_string();
            let cache_tid = track_id.to_string();
            let shared = Arc::new((
                std::sync::Mutex::new((std::collections::VecDeque::<Vec<u8>>::new(), false)),
                std::sync::Condvar::new(),
            ));
            let prod_s = shared.clone();
            let producer_cancel = cancel.clone();
            thread::spawn(move || {
                for attempt in 0..2 {
                    let mut received = 0;
                    let mut cache = Some(Vec::new());
                    let cancelled = || producer_cancel.load(Ordering::Relaxed);
                    let result = crate::https::request_stream(
                        &stream_url, None, &[], None, 45, 64 * 1024 * 1024, Some(&cancelled),
                        |chunk| {
                            if cancelled() {
                                return Err("Playback cancelled".into());
                            }
                            received += chunk.len();
                            if received <= MP3_CACHE_LIMIT {
                                if let Some(buf) = &mut cache {
                                    buf.extend_from_slice(chunk);
                                }
                            } else {
                                cache = None;
                            }
                            let (lock, cv) = &*prod_s;
                            lock.lock().unwrap().0.push_back(chunk.to_vec());
                            cv.notify_one();
                            Ok(())
                        },
                    );
                    if result.is_ok() && received != 0 {
                        if let Some(buf) = cache {
                            mp3_cache_put(cache_tid, buf);
                        }
                        break;
                    }
                    if cancelled() || received != 0 || attempt == 1 {
                        break;
                    }
                    thread::sleep(Duration::from_millis(150));
                }
                let (lock, cv) = &*prod_s;
                lock.lock().unwrap().1 = true;
                cv.notify_one();
            });
            thread::spawn(move || {
                let (lock, cv) = &*shared;
                loop {
                    let next = {
                        let mut queue = lock.lock().unwrap();
                        while queue.0.is_empty() && !queue.1 {
                            queue = cv.wait(queue).unwrap();
                        }
                        queue.0.pop_front()
                    };
                    let Some(bytes) = next else { break };
                    if cancel.load(Ordering::Relaxed) || dec_in.write_chunk(&bytes).is_err() {
                        cancel.store(true, Ordering::Relaxed);
                        break;
                    }
                }
                dec_in.finish();
            });
            return Ok(pipe);
        }
        Err("No audio stream decoder found (install ffmpeg, mpg123, madplay, or atri-mp3dec)".into())
    }

    pub(crate) fn has_audio(&self) -> bool {
        match &self.backend {
            PipelineBackend::Persistent { gen, ready_gen, .. } => {
                ready_gen.load(Ordering::Acquire) == *gen
            }
            PipelineBackend::Legacy { ready, .. } => {
                ready.as_ref().is_none_or(|r| r.load(Ordering::Acquire))
            }
        }
    }

    pub(crate) fn set_paused(&mut self, pause: bool) {
        match &self.backend {
            PipelineBackend::Persistent { .. } => {
                send_mp3dec_ctrl(if pause { "PAUSE 1" } else { "PAUSE 0" });
            }
            PipelineBackend::Legacy { decoder, sink, .. } => {
                let sig = if pause { SIGSTOP_NUM } else { SIGCONT_NUM };
                unsafe {
                    kill(decoder.id() as i32, sig);
                    if let Some(ref s) = sink {
                        kill(s.id() as i32, sig);
                    }
                }
            }
        }
        self.paused = pause;
    }

    pub(crate) fn is_finished(&mut self) -> bool {
        if self.paused {
            return false;
        }
        let exited = match &mut self.backend {
            PipelineBackend::Persistent { gen, eos_gen, alive, .. } => {
                eos_gen.load(Ordering::Acquire) == *gen || !alive.load(Ordering::Acquire)
            }
            PipelineBackend::Legacy { decoder, sink, .. } => {
                if let Some(ref mut s) = sink {
                    matches!(s.try_wait(), Ok(Some(_)))
                } else {
                    matches!(decoder.try_wait(), Ok(Some(_)))
                }
            }
        };
        if !exited {
            return false;
        }
        // Guard against rapid-skip loops if a stream exits prematurely (< 1s)
        self.started_at.elapsed() >= Duration::from_millis(1000)
    }

    pub(crate) fn stop_fast(self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        if let PipelineBackend::Persistent { gen, .. } = self.backend {
            send_mp3dec_ctrl(&format!("STOP {gen}"));
            return;
        }
        thread::spawn(move || {
            self.stop();
        });
    }

    pub(crate) fn stop(mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        match &mut self.backend {
            PipelineBackend::Persistent { gen, .. } => {
                send_mp3dec_ctrl(&format!("STOP {gen}"));
            }
            PipelineBackend::Legacy { decoder, sink, .. } => {
                if self.paused {
                    let sig = SIGCONT_NUM;
                    unsafe {
                        kill(decoder.id() as i32, sig);
                        if let Some(ref s) = sink {
                            kill(s.id() as i32, sig);
                        }
                    }
                    self.paused = false;
                }
                // Gracefully stop ALSA sink FIRST (SIGTERM=15) so PCM closes cleanly without DC pop/click
                if let Some(mut s) = sink.take() {
                    unsafe {
                        kill(s.id() as i32, 15);
                    }
                    let deadline = std::time::Instant::now() + Duration::from_millis(80);
                    while matches!(s.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
                        thread::sleep(Duration::from_millis(10));
                    }
                    if matches!(s.try_wait(), Ok(None)) {
                        let _ = s.kill();
                    }
                    let _ = s.wait();
                }
                if matches!(decoder.try_wait(), Ok(None)) {
                    let _ = decoder.kill();
                }
                let _ = decoder.wait();
            }
        }
    }
}

