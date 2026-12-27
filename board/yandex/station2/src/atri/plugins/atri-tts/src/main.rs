use atri_plugin_sdk::{
    bus_channel, load_plugin_settings, run_service_plugin, BusSender, AtriMessage, AtriPlugin,
    MSG_AUDIO_OUTPUT_END, MSG_AUDIO_OUTPUT_START, MSG_SPEAK, MSG_STOP,
    MSG_WAKEWORD,
};
use atri_ai_client::AiClient;
use serde_json::json;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
static SPEAK_GEN: AtomicU64 = AtomicU64::new(0);
use std::sync::{Arc, Mutex};
use std::net::UdpSocket;
use std::time::Instant;
use tracing::{error, info};

const SR: u32 = 16000;

pub fn synthesize_chime_pcm(whisper: bool) -> Vec<u8> {
    let samples = (SR as usize * 75) / 1000; // 75 ms crisp chime
    let amp = if whisper { 2600.0f32 } else { 7200.0f32 };
    let mut pcm = Vec::with_capacity(samples * 2);
    for i in 0..samples {
        let t = i as f32 / SR as f32;
        let env = (i as f32 / 120.0).min(1.0) * ((samples - i) as f32 / 240.0).min(1.0);
        let freq = if i < samples / 2 { 660.0 } else { 880.0 };
        let v = ((2.0 * std::f32::consts::PI * freq * t).sin() * amp * env) as i16;
        pcm.extend_from_slice(&v.to_le_bytes());
    }
    pcm
}

pub fn scale_wav_pcm(wav: &mut [u8], gain: f32) {
    if wav.len() <= 44 || (gain - 1.0).abs() < 0.01 {
        return;
    }
    for chunk in wav[44..].chunks_exact_mut(2) {
        let s = i16::from_le_bytes([chunk[0], chunk[1]]) as f32;
        let scaled = (s * gain).clamp(-32768.0, 32767.0) as i16;
        let b = scaled.to_le_bytes();
        chunk[0] = b[0];
        chunk[1] = b[1];
    }
}

fn detect_mp3_sample_rate(data: &[u8]) -> Option<u32> {
    let mut i = 0usize;
    if data.len() > 10 && &data[..3] == b"ID3" {
        let size = ((data[6] as usize & 0x7f) << 21)
            | ((data[7] as usize & 0x7f) << 14)
            | ((data[8] as usize & 0x7f) << 7)
            | (data[9] as usize & 0x7f);
        i = (10 + size).min(data.len());
    }
    let limit = (i + 4096).min(data.len().saturating_sub(4));
    while i < limit {
        if data[i] == 0xFF && (data[i + 1] & 0xE0) == 0xE0 {
            let ver = (data[i + 1] >> 3) & 0x03;
            let sr_idx = ((data[i + 2] >> 2) & 0x03) as usize;
            if sr_idx < 3 {
                let sr = match ver {
                    3 => [44100, 48000, 32000][sr_idx], // MPEG1
                    2 => [22050, 24000, 16000][sr_idx], // MPEG2
                    0 => [11025, 12000, 8000][sr_idx],  // MPEG2.5
                    _ => continue,
                };
                return Some(sr);
            }
        }
        i += 1;
    }
    None
}

/// Precompute a 40ms-per-bucket normalized [0.0..1.0] speech amplitude envelope from a 16-bit WAV
/// so the LED mouth strip moves in exact real-time lip-sync with the spoken TTS audio.
fn compute_wav_envelope_40ms(wav: &[u8]) -> Vec<f32> {
    if wav.len() <= 44 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Vec::new();
    }
    let channels = u16::from_le_bytes([wav[22], wav[23]]).max(1) as usize;
    let sample_rate = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]).max(8000) as usize;
    // Find actual "data" chunk offset
    let mut off = 12usize;
    while off + 8 <= wav.len() {
        let id = &wav[off..off + 4];
        let sz = u32::from_le_bytes([wav[off + 4], wav[off + 5], wav[off + 6], wav[off + 7]]) as usize;
        if id == b"data" {
            off += 8;
            break;
        }
        off = off.saturating_add(8 + sz);
    }
    if off >= wav.len() {
        off = 44;
    }
    let pcm = &wav[off..];
    let bytes_per_frame = channels * 2;
    let bucket_frames = (sample_rate * 40) / 1000; // 40ms per bucket (25 Hz)
    let bucket_bytes = (bucket_frames * bytes_per_frame).max(bytes_per_frame);
    let mut raw_rms = Vec::with_capacity(pcm.len() / bucket_bytes + 1);
    let mut peak = 1.0f32;
    for chunk in pcm.chunks(bucket_bytes) {
        let mut sum = 0.0f64;
        let mut n = 0usize;
        for s in chunk.chunks_exact(2) {
            let v = i16::from_le_bytes([s[0], s[1]]) as f64;
            sum += v * v;
            n += 1;
        }
        let rms = if n > 0 { (sum / n as f64).sqrt() as f32 } else { 0.0 };
        if rms > peak {
            peak = rms;
        }
        raw_rms.push(rms);
    }
    let norm = (peak * 0.85).max(1200.0);
    raw_rms
        .into_iter()
        .map(|r| {
            let v = (r / norm).clamp(0.0, 1.0);
            if v < 0.08 { 0.0 } else { v.powf(0.75) }
        })
        .collect()
}

fn send_voice_level(sock: Option<&UdpSocket>, level: f32) {
    if let Some(s) = sock {
        let msg = format!("level:{:.3}\n", level.clamp(0.0, 1.0));
        let _ = s.send_to(msg.as_bytes(), "127.0.0.1:5055");
    }
}

fn set_visual_state(ring_args: &[&str], screen_args: &[&str], mode: &str) {
    let _ = std::fs::create_dir_all("/var/run/atrios");
    let _ = std::fs::write("/var/run/atrios/screen_mode", format!("{mode}\n"));
    let _ = Command::new("/usr/bin/pkill")
        .args(["-f", "light screen"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    // Kill any lingering long-running `light ring <anim>` child before switching ring state
    let _ = Command::new("/usr/bin/pkill")
        .args(["-f", "light ring"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if matches!(ring_args.first(), Some(&"off") | Some(&"fill")) {
        let _ = Command::new("/usr/lib/atrios/light")
            .arg("ring")
            .args(ring_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    } else {
        let _ = Command::new("/usr/lib/atrios/light")
            .arg("ring")
            .args(ring_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    // `light screen eyes ...` runs an infinite animation loop and MUST be spawned,
    // never waited on with `.status()`, otherwise TTS playback never starts!
    if screen_args.first() == Some(&"eyes") {
        let _ = Command::new("/usr/lib/atrios/light")
            .arg("screen")
            .args(screen_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    } else {
        let _ = Command::new("/usr/lib/atrios/light")
            .arg("screen")
            .args(screen_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}



struct TtsAudioPlugin {
    sender: BusSender,
    active_child: Arc<Mutex<Option<Child>>>,
    cancelled: Arc<AtomicBool>,
}

impl TtsAudioPlugin {
    fn stop_playback(&self) {
        SPEAK_GEN.fetch_add(1, Ordering::SeqCst);
        self.cancelled.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.active_child.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        // Kill any orphaned child from /bin/sh pipeline (atri-mp3dec | aplay) or active wav aplay
        for pat in ["atrios-tts-out", "atri-mp3dec", "aplay -q -D default -t raw"] {
            let _ = Command::new("/usr/bin/pkill")
                .args(["-9", "-f", pat])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }

    fn play_chime(&self, whisper: bool) {
        let pcm = synthesize_chime_pcm(whisper);
        std::thread::spawn(move || {
            if let Ok(mut child) = Command::new("/usr/bin/aplay")
                .args(["-q", "-t", "raw", "-f", "S16_LE", "-r", "16000", "-c", "1"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(&pcm);
                }
                let _ = child.wait();
            }
        });
    }

    fn speak_async(&self, utterance: String, whisper: bool, emotion: String, no_followup: bool) {
        self.stop_playback();
        self.cancelled.store(false, Ordering::SeqCst);
        let my_gen = SPEAK_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        let sender = self.sender.clone();
        let active_child = Arc::clone(&self.active_child);
        let cancelled = Arc::clone(&self.cancelled);

        std::thread::spawn(move || {
            let t0 = Instant::now();
            let settings = load_plugin_settings("atri-tts");
            let speed = settings
                .get("speed")
                .and_then(|v| v.as_i64())
                .unwrap_or(155)
                .clamp(100, 220)
                .to_string();
            let cancel_request = || cancelled.load(Ordering::SeqCst) || SPEAK_GEN.load(Ordering::SeqCst) != my_gen;

            let _ = sender.emit(AtriMessage::new(
                MSG_AUDIO_OUTPUT_START,
                json!({"whisper": whisper}),
            ));
            let eye_variant = match emotion.as_str() {
                "happy" | "excited" => "speaking:happy",
                "sad" => "speaking:sad",
                "angry" => "speaking:angry",
                _ => "speaking:default",
            };
            // Keep `eyes thinking` + `ring violet_thinking` running until TTS synthesis
            // finishes and audio playback actually starts!

            let voice = if whisper { "ru+whisper" } else { "ru" };
            let _ = (&speed, voice);
            let mut synth_failed = false;
            let wav_result: Result<Vec<u8>, String> = AiClient::load().and_then(|client| {
                client.synthesize_cancellable(&utterance, &emotion, &cancel_request)
            });

            match wav_result {
                Ok(mut wav) => {
                    let is_wav = wav.len() > 44 && &wav[..4] == b"RIFF" && &wav[8..12] == b"WAVE";
                    if whisper && is_wav {
                        scale_wav_pcm(&mut wav, 0.35);
                    }
                    let synth_ms = t0.elapsed().as_millis() as u64;
                    if !cancelled.load(Ordering::SeqCst) && SPEAK_GEN.load(Ordering::SeqCst) == my_gen {
                        let spawn_res = if is_wav {
                            let wav_path = "/tmp/atrios-tts-out.wav";
                            if std::fs::write(wav_path, &wav).is_ok() {
                                Command::new("/usr/bin/aplay")
                                    .args(["-q", "-D", "default", wav_path])
                                    .stdin(Stdio::null())
                                    .stdout(Stdio::null())
                                    .stderr(Stdio::null())
                                    .spawn()
                            } else {
                                Err(std::io::Error::new(std::io::ErrorKind::Other, "failed to write wav"))
                            }
                        } else {
                            // MP3 stream from OpenRouter TTS (ElevenLabs / Fish Audio / OpenAI)
                            let mp3_path = "/tmp/atrios-tts-out.mp3";
                            let sr = detect_mp3_sample_rate(&wav).unwrap_or(24000);
                            if std::fs::write(mp3_path, &wav).is_ok() {
                                let cmd = format!(
                                    "/usr/bin/atri-mp3dec < {mp3_path} | /usr/bin/aplay -q -D default -t raw -f S16_LE -r {sr} -c 2"
                                );
                                Command::new("/bin/sh")
                                    .args(["-c", &cmd])
                                    .stdin(Stdio::null())
                                    .stdout(Stdio::null())
                                    .stderr(Stdio::null())
                                    .spawn()
                            } else {
                                Err(std::io::Error::new(std::io::ErrorKind::Other, "failed to write mp3"))
                            }
                        };
                        let envelope = if is_wav {
                            compute_wav_envelope_40ms(&wav)
                        } else {
                            Vec::new()
                        };
                        match spawn_res {
                            Ok(child) => {
                                // Start speaking eyes & violet ring at the exact moment audio begins!
                                set_visual_state(&["fill", "122", "90", "248"], &["eyes", eye_variant], "ai");
                                let udp_sock = UdpSocket::bind("127.0.0.1:0").ok();
                                {
                                    if let Ok(mut g) = active_child.lock() {
                                        *g = Some(child);
                                    }
                                }
                                if cancelled.load(Ordering::SeqCst) || SPEAK_GEN.load(Ordering::SeqCst) != my_gen {
                                    if let Ok(mut g) = active_child.lock() {
                                        if let Some(mut c) = g.take() {
                                            let _ = c.kill();
                                            let _ = c.wait();
                                        }
                                    }
                                    for pat in ["atrios-tts-out", "atri-mp3dec", "aplay -q -D default -t raw"] {
                                        let _ = Command::new("/usr/bin/pkill")
                                            .args(["-9", "-f", pat])
                                            .stdin(Stdio::null())
                                            .stdout(Stdio::null())
                                            .stderr(Stdio::null())
                                            .status();
                                    }
                                }
                                let play_start = Instant::now();
                                // Wait for playback completion while streaming exact lip-sync mouth level
                                loop {
                                    let elapsed = play_start.elapsed();
                                    if cancelled.load(Ordering::SeqCst) || SPEAK_GEN.load(Ordering::SeqCst) != my_gen || elapsed > std::time::Duration::from_secs(25) {
                                        if let Ok(mut g) = active_child.lock() {
                                            if let Some(mut c) = g.take() {
                                                let _ = c.kill();
                                                let _ = c.wait();
                                            }
                                        }
                                        for pat in ["atrios-tts-out", "atri-mp3dec", "aplay -q -D default -t raw"] {
                                            let _ = Command::new("/usr/bin/pkill")
                                                .args(["-9", "-f", pat])
                                                .stdin(Stdio::null())
                                                .stdout(Stdio::null())
                                                .stderr(Stdio::null())
                                                .status();
                                        }
                                        break;
                                    }
                                    if !envelope.is_empty() {
                                        let idx = (elapsed.as_millis() as usize) / 40;
                                        let lvl = envelope.get(idx).copied().unwrap_or(0.0);
                                        send_voice_level(udp_sock.as_ref(), lvl);
                                    }
                                    let done = active_child
                                        .lock()
                                        .ok()
                                        .and_then(|mut g| {
                                            if let Some(c) = g.as_mut() {
                                                match c.try_wait() {
                                                    Ok(Some(_)) => {
                                                        g.take();
                                                        Some(true)
                                                    }
                                                    Ok(None) => Some(false),
                                                    Err(_) => {
                                                        g.take();
                                                        Some(true)
                                                    }
                                                }
                                            } else {
                                                Some(true)
                                            }
                                        })
                                        .unwrap_or(true);
                                    if done {
                                        break;
                                    }
                                    std::thread::sleep(std::time::Duration::from_millis(35));
                                }
                                send_voice_level(udp_sock.as_ref(), 0.0);
                                info!(
                                    synth_ms,
                                    total_ms = t0.elapsed().as_millis() as u64,
                                    whisper,
                                    "atri-tts: finished speak"
                                );
                            }
                            Err(e) => {
                                error!("aplay failed: {e}");
                                let _ = sender.emit(AtriMessage::plugin_error(
                                    "atri-tts",
                                    format!("aplay failed: {e}"),
                                ));
                            }
                        }
                    }
                }
                Err(msg) => {
                    synth_failed = true;
                    error!("{msg}");
                    let _ = sender.emit(AtriMessage::plugin_error("atri-tts", msg));
                }
            }

            let interrupted = synth_failed
                || cancelled.load(Ordering::SeqCst)
                || SPEAK_GEN.load(Ordering::SeqCst) != my_gen;
            let _ = sender.emit(AtriMessage::new(
                MSG_AUDIO_OUTPUT_END,
                if interrupted {
                    json!({"stopped": true})
                } else if no_followup {
                    json!({"no_followup": true})
                } else {
                    json!({})
                },
            ));
            if interrupted {
                set_visual_state(&["off"], &["clock"], "clock");
            }
        });
    }
}

impl AtriPlugin for TtsAudioPlugin {
    fn id(&self) -> &'static str {
        "atri-tts"
    }

    fn handle(&mut self, message: &AtriMessage) -> Vec<AtriMessage> {
        match message.message_type.as_str() {
            MSG_STOP => {
                info!("atri-tts: received atri.stop -> interrupting playback");
                self.stop_playback();
                set_visual_state(&["off"], &["clock"], "clock");
                vec![AtriMessage::new(MSG_AUDIO_OUTPUT_END, json!({"stopped": true}))]
            }
            MSG_WAKEWORD => {
                let whisper = message
                    .data
                    .get("whisper")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                self.play_chime(whisper);
                Vec::new()
            }
            MSG_SPEAK => {
                let utterance = message
                    .data
                    .get("utterance")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let whisper = message
                    .data
                    .get("whisper")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let emotion = message
                    .data
                    .get("emotion")
                    .and_then(|v| v.as_str())
                    .filter(|v| v.len() <= 32)
                    .unwrap_or("neutral")
                    .to_string();
                if !utterance.is_empty() {
                    let no_followup = message.data.get("no_followup").and_then(|v| v.as_bool()).unwrap_or(false);
                self.speak_async(utterance, whisper, emotion, no_followup);
                }
                Vec::new()
            }
            _ => Vec::new(),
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
    if std::path::Path::new("/usr/bin/aplay").is_file() {
        let _ = sender.emit(AtriMessage::plugin_status("atri-tts", true, ""));
    } else {
        let _ = sender.emit(AtriMessage::plugin_status("atri-tts", false, "aplay is missing"));
        let _ = sender.emit(AtriMessage::plugin_error("atri-tts", "aplay is missing"));
    }
    let plugin = TtsAudioPlugin {
        sender,
        active_child: Arc::new(Mutex::new(None)),
        cancelled: Arc::new(AtomicBool::new(false)),
    };
    run_service_plugin(plugin, rx).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chime_and_whisper_scaling_stay_in_pcm16_bounds() {
        let normal = synthesize_chime_pcm(false);
        let quiet = synthesize_chime_pcm(true);
        assert_eq!(normal.len(), quiet.len());
        assert_eq!(normal.len(), (SR as usize * 75 / 1000) * 2);

        let mut wav = vec![0u8; 44 + 8];
        for (i, s) in [10000i16, -10000, 20000, -20000].iter().enumerate() {
            wav[44 + i * 2..44 + i * 2 + 2].copy_from_slice(&s.to_le_bytes());
        }
        scale_wav_pcm(&mut wav, 0.35);
        let s0 = i16::from_le_bytes([wav[44], wav[45]]);
        assert!((s0 - 3500).abs() <= 1);
    }
}
