//! Hybrid speaker identification (up to 8 enrolled speakers, auto-clustering up to 5 sequentially).
//! Primary:  Resident WeSpeaker CAM++ ONNX neural embedding host (/usr/lib/atrios/atri-speaker-host,
//!           512-dim L2-normalized embeddings, runs once per utterance on Cortex-A55).
//! Fallback: Lightweight 26-dim acoustic voiceprint (if neural model/host is unavailable).

use std::f32::consts::PI;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub const VOICEPRINTS_FILE: &str = "/var/lib/atrios/atri/voiceprints.json";
pub const SPEAKER_HOST_BIN: &str = "/usr/lib/atrios/atri-speaker-host";
pub const SPEAKER_MODEL_PATH: &str = "/usr/share/atrios/models/speaker/campplus.onnx";

pub const MAX_SPEAKERS: usize = 8;
pub const AUTO_ENROLL_LIMIT: usize = 5;
pub const NEURAL_DIM: usize = 512;
pub const ACOUSTIC_DIM: usize = 26;

const MIN_SAMPLES_FOR_ID: usize = 16000 / 2; // 0.5 s minimum voiced audio

struct NeuralSpeakerHost {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl NeuralSpeakerHost {
    fn try_spawn() -> Option<Self> {
        if !Path::new(SPEAKER_HOST_BIN).is_file() || !Path::new(SPEAKER_MODEL_PATH).is_file() {
            return None;
        }
        let mut child = Command::new(SPEAKER_HOST_BIN)
            .env("LD_LIBRARY_PATH", "/usr/lib/atrios")
            .env("ATRI_SPEAKER_MODEL", SPEAKER_MODEL_PATH)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        let mut reader = BufReader::new(stdout);
        let mut ready = String::new();
        if reader.read_line(&mut ready).ok()? == 0 || ready.trim() != "READY" {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        tracing::info!("atri-listener: loaded CAM++ ONNX neural speaker-ID host");
        Some(Self {
            child,
            stdin,
            stdout: reader.into_inner(),
        })
    }

    fn embed(&mut self, pcm_bytes: &[u8]) -> Option<Vec<f32>> {
        if pcm_bytes.len() < MIN_SAMPLES_FOR_ID * 2 || (pcm_bytes.len() & 1) != 0 {
            return None;
        }
        let len_le = (pcm_bytes.len() as u32).to_le_bytes();
        self.stdin.write_all(&len_le).ok()?;
        self.stdin.write_all(pcm_bytes).ok()?;
        self.stdin.flush().ok()?;

        let mut dim_buf = [0u8; 4];
        self.stdout.read_exact(&mut dim_buf).ok()?;
        let dim = u32::from_le_bytes(dim_buf) as usize;
        if dim == 0 || dim > 1024 {
            return None;
        }
        let mut raw = vec![0u8; dim * 4];
        self.stdout.read_exact(&mut raw).ok()?;
        let emb: Vec<f32> = raw
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        Some(emb)
    }
}

impl Drop for NeuralSpeakerHost {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

#[derive(Debug, Clone)]
pub struct SpeakerProfile {
    pub id: String,
    pub name: String,
    pub embedding: Vec<f32>,
    pub samples: u32,
}

#[derive(Debug, Clone)]
pub struct SpeakerMatch {
    pub id: String,
    pub name: String,
    pub score: f32,
    pub neural: bool,
}

pub struct VoiceprintStore {
    pub speakers: Vec<SpeakerProfile>,
    pub last_speaker_id: String,
    pub dim: usize,
    neural: Option<NeuralSpeakerHost>,
}

impl Default for VoiceprintStore {
    fn default() -> Self {
        Self {
            speakers: Vec::new(),
            last_speaker_id: String::new(),
            dim: ACOUSTIC_DIM,
            neural: None,
        }
    }
}

impl VoiceprintStore {
    pub fn load() -> Self {
        let neural = NeuralSpeakerHost::try_spawn();
        let target_dim = if neural.is_some() { NEURAL_DIM } else { ACOUSTIC_DIM };
        let mut store = Self::load_from(VOICEPRINTS_FILE, target_dim);
        store.neural = neural;
        store
    }

    pub fn load_from(path: &str, target_dim: usize) -> Self {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(_) => {
                return Self {
                    dim: target_dim,
                    ..Self::default()
                }
            }
        };
        let v: serde_json::Value = match serde_json::from_str(&raw) {
            Ok(val) => val,
            Err(_) => {
                return Self {
                    dim: target_dim,
                    ..Self::default()
                }
            }
        };
        let last_speaker_id = v
            .get("last_speaker_id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut speakers = Vec::new();
        if let Some(arr) = v.get("speakers").and_then(serde_json::Value::as_array) {
            for item in arr {
                let id = match item.get("id").and_then(serde_json::Value::as_str) {
                    Some(s) if !s.is_empty() => s.to_string(),
                    _ => continue,
                };
                let name = item
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(&id)
                    .to_string();
                let samples = item
                    .get("samples")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(1) as u32;
                let embedding: Vec<f32> = item
                    .get("embedding")
                    .and_then(serde_json::Value::as_array)
                    .map(|ea| {
                        ea.iter()
                            .filter_map(serde_json::Value::as_f64)
                            .map(|f| f as f32)
                            .collect()
                    })
                    .unwrap_or_default();
                // Automatically ignore profiles whose embedding dim doesn't match the active engine.
                if embedding.len() == target_dim {
                    speakers.push(SpeakerProfile {
                        id,
                        name,
                        embedding,
                        samples,
                    });
                }
            }
        }
        Self {
            speakers,
            last_speaker_id,
            dim: target_dim,
            neural: None,
        }
    }

    pub fn save(&self) {
        self.save_to(VOICEPRINTS_FILE);
    }

    pub fn save_to(&self, path: &str) {
        if let Some(parent) = Path::new(path).parent() {
            let _ = fs::create_dir_all(parent);
        }
        let arr: Vec<serde_json::Value> = self
            .speakers
            .iter()
            .map(|s| {
                serde_json::json!({
                    "id": s.id,
                    "name": s.name,
                    "samples": s.samples,
                    "embedding": s.embedding,
                })
            })
            .collect();
        let doc = serde_json::json!({
            "engine": if self.neural.is_some() { "campplus-onnx" } else { "acoustic-26" },
            "dim": self.dim,
            "last_speaker_id": self.last_speaker_id,
            "speakers": arr,
        });
        if let Ok(json) = serde_json::to_string_pretty(&doc) {
            let _ = fs::write(path, json);
        }
    }

    fn extract(&mut self, pcm_bytes: &[u8]) -> Option<(Vec<f32>, bool)> {
        if let Some(host) = self.neural.as_mut() {
            if let Some(emb) = host.embed(pcm_bytes) {
                return Some((emb, true));
            }
            // Host crashed/exited -> gracefully fall back to acoustic-26.
            tracing::warn!("CAM++ speaker host returned error; falling back to acoustic-26");
            self.neural = None;
            self.speakers.retain(|s| s.embedding.len() == ACOUSTIC_DIM);
            self.dim = ACOUSTIC_DIM;
        }
        extract_voiceprint_from_pcm16(pcm_bytes).map(|v| (v, false))
    }

    pub fn identify_or_enroll_pcm(&mut self, pcm_bytes: &[u8], persist: bool) -> Option<SpeakerMatch> {
        let (emb, neural) = self.extract(pcm_bytes)?;
        let allow_new = pcm_bytes.len() >= 16000 * 2 * 9 / 10; // >= 0.9s to auto-create new profile
        let (res, dirty) = self.identify_or_enroll_vec(&emb, neural, allow_new);
        if persist && dirty {
            self.save();
        }
        Some(res)
    }

    pub fn identify_or_enroll_vec(&mut self, emb: &[f32], neural: bool, allow_new: bool) -> (SpeakerMatch, bool) {
        let (match_thr, update_thr) = if neural { (0.46, 0.62) } else { (0.76, 0.86) };
        let mut best_idx: Option<usize> = None;
        let mut best_score = -1.0f32;
        for (idx, sp) in self.speakers.iter().enumerate() {
            let sc = cosine_sim(&sp.embedding, emb);
            if sc > best_score {
                best_score = sc;
                best_idx = Some(idx);
            }
        }
        if let Some(idx) = best_idx {
            if best_score >= match_thr || !allow_new || self.speakers.len() >= AUTO_ENROLL_LIMIT {
                let sp = &mut self.speakers[idx];
                if best_score >= update_thr {
                    let alpha = (1.0 / (sp.samples.min(16) as f32 + 1.0)).clamp(0.06, 0.25);
                    for (dst, src) in sp.embedding.iter_mut().zip(emb.iter()) {
                        *dst = *dst * (1.0 - alpha) + *src * alpha;
                    }
                    l2_normalize(&mut sp.embedding);
                }
                sp.samples = sp.samples.saturating_add(1);
                let dirty = best_score >= update_thr && (sp.samples <= 3 || sp.samples % 5 == 0);
                let m = SpeakerMatch {
                    id: sp.id.clone(),
                    name: sp.name.clone(),
                    score: best_score,
                    neural,
                };
                self.last_speaker_id = m.id.clone();
                return (m, dirty);
            }
        }
        let next_num = self.next_speaker_num();
        let id = format!("speaker_{next_num}");
        let name = format!("Собеседник {next_num}");
        self.speakers.push(SpeakerProfile {
            id: id.clone(),
            name: name.clone(),
            embedding: emb.to_vec(),
            samples: 1,
        });
        self.last_speaker_id = id.clone();
        (
            SpeakerMatch {
                id,
                name,
                score: 1.0,
                neural,
            },
            true,
        )
    }

    pub fn enroll_named_pcm(&mut self, pcm_bytes: &[u8], name: &str, persist: bool) -> Option<SpeakerMatch> {
        let clean = name.trim();
        if clean.is_empty() || clean.len() > 40 {
            return None;
        }
        let (emb, neural) = self.extract(pcm_bytes)?;
        let res = self.enroll_named_vec(&emb, clean, neural);
        if persist {
            self.save();
        }
        Some(res)
    }

    pub fn enroll_named_vec(&mut self, emb: &[f32], name: &str, neural: bool) -> SpeakerMatch {
        let lower = name.to_lowercase();
        if let Some(sp) = self.speakers.iter_mut().find(|s| s.name.to_lowercase() == lower) {
            sp.embedding = emb.to_vec();
            sp.samples = sp.samples.saturating_add(1);
            let m = SpeakerMatch {
                id: sp.id.clone(),
                name: sp.name.clone(),
                score: 1.0,
                neural,
            };
            self.last_speaker_id = m.id.clone();
            return m;
        }
        if self.speakers.len() >= MAX_SPEAKERS {
            if let Some((min_idx, _)) = self
                .speakers
                .iter()
                .enumerate()
                .min_by_key(|(_, s)| s.samples)
            {
                let id = self.speakers[min_idx].id.clone();
                self.speakers[min_idx] = SpeakerProfile {
                    id: id.clone(),
                    name: name.to_string(),
                    embedding: emb.to_vec(),
                    samples: 1,
                };
                self.last_speaker_id = id.clone();
                return SpeakerMatch {
                    id,
                    name: name.to_string(),
                    score: 1.0,
                    neural,
                };
            }
        }
        let next_num = self.next_speaker_num();
        let id = format!("speaker_{next_num}");
        self.speakers.push(SpeakerProfile {
            id: id.clone(),
            name: name.to_string(),
            embedding: emb.to_vec(),
            samples: 1,
        });
        self.last_speaker_id = id.clone();
        SpeakerMatch {
            id,
            name: name.to_string(),
            score: 1.0,
            neural,
        }
    }

    pub fn forget_speaker(&mut self, speaker_id: &str, persist: bool) -> bool {
        let before = self.speakers.len();
        self.speakers.retain(|s| s.id != speaker_id);
        let removed = self.speakers.len() < before;
        if removed && self.last_speaker_id == speaker_id {
            self.last_speaker_id.clear();
        }
        if persist && removed {
            self.save();
        }
        removed
    }

    fn next_speaker_num(&self) -> usize {
        for n in 1..=MAX_SPEAKERS + 4 {
            let candidate = format!("speaker_{n}");
            if !self.speakers.iter().any(|s| s.id == candidate) {
                return n;
            }
        }
        self.speakers.len() + 1
    }
}

fn l2_normalize(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-6 {
        let inv = 1.0 / norm;
        for x in v.iter_mut() {
            *x *= inv;
        }
    }
}

fn cosine_sim(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return -1.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = (na * nb).sqrt();
    if denom < 1e-6 {
        -1.0
    } else {
        dot / denom
    }
}

/// Fallback 26-dim acoustic voiceprint from 16 kHz mono PCM16 bytes.
pub fn extract_voiceprint_from_pcm16(pcm_bytes: &[u8]) -> Option<Vec<f32>> {
    if pcm_bytes.len() < MIN_SAMPLES_FOR_ID * 2 {
        return None;
    }
    let samples: Vec<f32> = pcm_bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect();
    const FRAME_LEN: usize = 512;
    const HOP_LEN: usize = 256;
    const N_BANDS: usize = 16;
    const BAND_FREQS: [f32; N_BANDS] = [
        125.0, 200.0, 290.0, 395.0, 520.0, 665.0, 840.0, 1045.0,
        1290.0, 1580.0, 1930.0, 2350.0, 2860.0, 3480.0, 4250.0, 5200.0,
    ];
    let sr = 16000.0f32;
    let mut frame_rms = Vec::new();
    let mut off = 0;
    while off + FRAME_LEN <= samples.len() {
        let mut sq = 0.0f32;
        for &s in &samples[off..off + FRAME_LEN] {
            sq += s * s;
        }
        frame_rms.push((sq / FRAME_LEN as f32).sqrt());
        off += HOP_LEN;
    }
    let max_rms = frame_rms.iter().copied().fold(0.0f32, f32::max);
    if max_rms < 0.002 {
        return None;
    }
    let active_thr = (max_rms * 0.22).max(0.0015);
    let hann: Vec<f32> = (0..FRAME_LEN)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (FRAME_LEN - 1) as f32).cos())
        .collect();
    let coeffs: [f32; N_BANDS] = {
        let mut c = [0.0f32; N_BANDS];
        for (i, &f) in BAND_FREQS.iter().enumerate() {
            let k = f * FRAME_LEN as f32 / sr;
            c[i] = 2.0 * (2.0 * PI * k / FRAME_LEN as f32).cos();
        }
        c
    };
    let mut band_acc = [0.0f32; N_BANDS];
    let mut pitch_vals = Vec::new();
    let mut zcr_sum = 0.0f32;
    let mut centroid_sum = 0.0f32;
    let mut rolloff_sum = 0.0f32;
    let mut flatness_sum = 0.0f32;
    let mut active_count = 0usize;
    let mut buf = [0.0f32; FRAME_LEN];
    for (fi, &rms) in frame_rms.iter().enumerate() {
        if rms < active_thr {
            continue;
        }
        let frame = &samples[fi * HOP_LEN..fi * HOP_LEN + FRAME_LEN];
        let mut zcr = 0u32;
        for i in 0..FRAME_LEN {
            let pre = if i == 0 { frame[0] } else { frame[i] - 0.92 * frame[i - 1] };
            buf[i] = pre * hann[i];
            if i > 0 && ((frame[i] >= 0.0) != (frame[i - 1] >= 0.0)) {
                zcr += 1;
            }
        }
        zcr_sum += zcr as f32 / FRAME_LEN as f32;
        let mut powers = [0.0f32; N_BANDS];
        let mut p_sum = 1e-12f32;
        let mut log_sum = 0.0f32;
        let mut w_freq = 0.0f32;
        for b in 0..N_BANDS {
            let coeff = coeffs[b];
            let mut q1 = 0.0f32;
            let mut q2 = 0.0f32;
            for &x in &buf {
                let q0 = coeff * q1 - q2 + x;
                q2 = q1;
                q1 = q0;
            }
            let p = (q1 * q1 + q2 * q2 - coeff * q1 * q2).max(1e-12);
            powers[b] = p;
            let lp = p.ln();
            band_acc[b] += lp;
            log_sum += lp;
            p_sum += p;
            w_freq += p * BAND_FREQS[b];
        }
        centroid_sum += (w_freq / p_sum) / 5200.0;
        flatness_sum += ((log_sum / N_BANDS as f32).exp() / (p_sum / N_BANDS as f32 + 1e-12)).clamp(0.0, 1.0);
        let mut cum = 0.0f32;
        let mut ro_idx = N_BANDS - 1;
        for b in 0..N_BANDS {
            cum += powers[b];
            if cum >= p_sum * 0.85 {
                ro_idx = b;
                break;
            }
        }
        rolloff_sum += BAND_FREQS[ro_idx] / 5200.0;
        let energy0: f32 = frame.iter().map(|s| s * s).sum();
        if energy0 > 1e-5 {
            let (mut best_lag, mut best_ac) = (0usize, 0.0f32);
            for lag in 42..=213 {
                let mut ac = 0.0f32;
                for i in 0..(FRAME_LEN - lag) {
                    ac += frame[i] * frame[i + lag];
                }
                let nac = ac / energy0;
                if nac > best_ac {
                    best_ac = nac;
                    best_lag = lag;
                }
            }
            if best_ac > 0.35 && best_lag > 0 {
                pitch_vals.push(sr / best_lag as f32);
            }
        }
        active_count += 1;
    }
    if active_count < 6 {
        return None;
    }
    let inv_n = 1.0 / active_count as f32;
    for b in &mut band_acc {
        *b *= inv_n;
    }
    let mean = band_acc.iter().sum::<f32>() / N_BANDS as f32;
    let sd = (band_acc.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / N_BANDS as f32).sqrt().max(1e-4);
    let mut emb = Vec::with_capacity(ACOUSTIC_DIM);
    for &b in &band_acc {
        emb.push(((b - mean) / sd) * 0.55);
    }
    for sl in [&band_acc[0..4], &band_acc[4..8], &band_acc[8..12], &band_acc[12..16]] {
        let r = sl.iter().sum::<f32>() / 4.0 - mean;
        emb.push((r / sd) * 0.45);
    }
    let (pm, ps) = if !pitch_vals.is_empty() {
        pitch_vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let med = pitch_vals[pitch_vals.len() / 2];
        let q1 = pitch_vals[pitch_vals.len() / 4];
        let q3 = pitch_vals[(pitch_vals.len() * 3) / 4];
        (((med - 170.0) / 85.0).clamp(-2.0, 2.0), ((q3 - q1) / 80.0).clamp(0.0, 2.0))
    } else {
        (0.0, 0.0)
    };
    emb.push(pm * 1.45);
    emb.push(ps * 0.50);
    emb.push(((centroid_sum * inv_n) - 0.35) * 1.5);
    emb.push(((rolloff_sum * inv_n) - 0.55) * 1.2);
    emb.push(((zcr_sum * inv_n) - 0.12) * 1.8);
    emb.push(((flatness_sum * inv_n) - 0.25) * 1.2);
    l2_normalize(&mut emb);
    Some(emb)
}
