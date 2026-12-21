//! Lightweight acoustic speaker voiceprint matcher (no extra neural model/RAM needed).
//! Distinguishes up to 8 enrolled speakers (auto-clustering up to 5 speakers sequentially)
//! from 16 kHz mono PCM16 utterances using a 28-dim L2-normalized spectral + pitch vector.

use std::f32::consts::PI;
use std::fs;
use std::path::Path;

pub const VOICEPRINTS_FILE: &str = "/var/lib/atrios/atri/voiceprints.json";
pub const MAX_SPEAKERS: usize = 8;
pub const AUTO_ENROLL_LIMIT: usize = 5;
pub const EMBED_DIM: usize = 26;
pub const MATCH_THRESHOLD: f32 = 0.80;
pub const UPDATE_THRESHOLD: f32 = 0.88;

const MIN_SAMPLES_FOR_ID: usize = 16000 / 2; // 0.5 s minimum voiced audio

#[derive(Debug, Clone)]
pub struct SpeakerProfile {
    pub id: String,
    pub name: String,
    pub embedding: Vec<f32>,
    pub samples: u32,
}

#[derive(Debug, Clone, Default)]
pub struct VoiceprintStore {
    pub speakers: Vec<SpeakerProfile>,
    pub last_speaker_id: String,
}

#[derive(Debug, Clone)]
pub struct SpeakerMatch {
    pub id: String,
    pub name: String,
    pub score: f32,
    pub is_new: bool,
}

impl VoiceprintStore {
    pub fn load() -> Self {
        Self::load_from(VOICEPRINTS_FILE)
    }

    pub fn load_from(path: &str) -> Self {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(_) => return Self::default(),
        };
        let v: serde_json::Value = match serde_json::from_str(&raw) {
            Ok(val) => val,
            Err(_) => return Self::default(),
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
                if embedding.len() == EMBED_DIM {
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
            "last_speaker_id": self.last_speaker_id,
            "speakers": arr,
        });
        if let Ok(json) = serde_json::to_string_pretty(&doc) {
            let _ = fs::write(path, json);
        }
    }

    pub fn identify_or_enroll_pcm(&mut self, pcm_bytes: &[u8], persist: bool) -> Option<SpeakerMatch> {
        let emb = extract_voiceprint_from_pcm16(pcm_bytes)?;
        let res = self.identify_or_enroll_vec(&emb);
        if persist {
            self.save();
        }
        Some(res)
    }

    pub fn identify_or_enroll_vec(&mut self, emb: &[f32]) -> SpeakerMatch {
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
            if best_score >= MATCH_THRESHOLD || self.speakers.len() >= AUTO_ENROLL_LIMIT {
                let sp = &mut self.speakers[idx];
                if best_score >= UPDATE_THRESHOLD {
                    let alpha = (1.0 / (sp.samples.min(12) as f32 + 1.0)).clamp(0.08, 0.25);
                    for (dst, src) in sp.embedding.iter_mut().zip(emb.iter()) {
                        *dst = *dst * (1.0 - alpha) + *src * alpha;
                    }
                    l2_normalize(&mut sp.embedding);
                }
                sp.samples = sp.samples.saturating_add(1);
                let m = SpeakerMatch {
                    id: sp.id.clone(),
                    name: sp.name.clone(),
                    score: best_score,
                    is_new: false,
                };
                self.last_speaker_id = m.id.clone();
                return m;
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
        SpeakerMatch {
            id,
            name,
            score: 1.0,
            is_new: true,
        }
    }

    pub fn enroll_named_pcm(&mut self, pcm_bytes: &[u8], name: &str, persist: bool) -> Option<SpeakerMatch> {
        let clean = name.trim();
        if clean.is_empty() || clean.len() > 40 {
            return None;
        }
        let emb = extract_voiceprint_from_pcm16(pcm_bytes)?;
        let res = self.enroll_named_vec(&emb, clean);
        if persist {
            self.save();
        }
        Some(res)
    }

    pub fn enroll_named_vec(&mut self, emb: &[f32], name: &str) -> SpeakerMatch {
        let lower = name.to_lowercase();
        if let Some(sp) = self.speakers.iter_mut().find(|s| s.name.to_lowercase() == lower) {
            sp.embedding = emb.to_vec();
            sp.samples = sp.samples.saturating_add(1);
            let m = SpeakerMatch {
                id: sp.id.clone(),
                name: sp.name.clone(),
                score: 1.0,
                is_new: false,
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
                    is_new: true,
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
            is_new: true,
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

/// Extract a 26-dim L2-normalized voiceprint from 16 kHz mono PCM16 bytes.
pub fn extract_voiceprint_from_pcm16(pcm_bytes: &[u8]) -> Option<Vec<f32>> {
    if pcm_bytes.len() < MIN_SAMPLES_FOR_ID * 2 {
        return None;
    }
    let samples: Vec<f32> = pcm_bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect();
    if samples.len() < MIN_SAMPLES_FOR_ID {
        return None;
    }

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
    if frame_rms.is_empty() {
        return None;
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
        let start = fi * HOP_LEN;
        let frame = &samples[start..start + FRAME_LEN];
        let mut zcr = 0u32;
        for i in 0..FRAME_LEN {
            let pre = if i == 0 {
                frame[0]
            } else {
                frame[i] - 0.92 * frame[i - 1]
            };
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
        let geo_mean = (log_sum / N_BANDS as f32).exp();
        let arith_mean = p_sum / N_BANDS as f32;
        flatness_sum += (geo_mean / (arith_mean + 1e-12)).clamp(0.0, 1.0);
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

        let mut best_lag = 0usize;
        let mut best_ac = 0.0f32;
        let energy0: f32 = frame.iter().map(|s| s * s).sum();
        if energy0 > 1e-5 {
            for lag in 42..=213 {
                let mut ac = 0.0f32;
                let n = FRAME_LEN - lag;
                for i in 0..n {
                    ac += frame[i] * frame[i + lag];
                }
                let norm_ac = ac / energy0;
                if norm_ac > best_ac {
                    best_ac = norm_ac;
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
    let band_mean = band_acc.iter().sum::<f32>() / N_BANDS as f32;
    let band_var = band_acc
        .iter()
        .map(|x| (x - band_mean) * (x - band_mean))
        .sum::<f32>()
        / N_BANDS as f32;
    let band_sd = band_var.sqrt().max(1e-4);

    let mut emb = Vec::with_capacity(EMBED_DIM);
    for &b in &band_acc {
        emb.push(((b - band_mean) / band_sd) * 0.55);
    }
    let r_low: f32 = band_acc[0..4].iter().sum::<f32>() / 4.0 - band_mean;
    let r_mid1: f32 = band_acc[4..8].iter().sum::<f32>() / 4.0 - band_mean;
    let r_mid2: f32 = band_acc[8..12].iter().sum::<f32>() / 4.0 - band_mean;
    let r_high: f32 = band_acc[12..16].iter().sum::<f32>() / 4.0 - band_mean;
    emb.push((r_low / band_sd) * 0.45);
    emb.push((r_mid1 / band_sd) * 0.45);
    emb.push((r_mid2 / band_sd) * 0.45);
    emb.push((r_high / band_sd) * 0.45);

    let (pitch_med, pitch_spread) = if !pitch_vals.is_empty() {
        pitch_vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let med = pitch_vals[pitch_vals.len() / 2];
        let q1 = pitch_vals[pitch_vals.len() / 4];
        let q3 = pitch_vals[(pitch_vals.len() * 3) / 4];
        (((med - 170.0) / 85.0).clamp(-2.0, 2.0), ((q3 - q1) / 80.0).clamp(0.0, 2.0))
    } else {
        (0.0, 0.0)
    };
    emb.push(pitch_med * 1.45);
    emb.push(pitch_spread * 0.50);
    emb.push(((centroid_sum * inv_n) - 0.35) * 1.5);
    emb.push(((rolloff_sum * inv_n) - 0.55) * 1.2);
    emb.push(((zcr_sum * inv_n) - 0.12) * 1.8);
    emb.push(((flatness_sum * inv_n) - 0.25) * 1.2);

    l2_normalize(&mut emb);
    Some(emb)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_voice(f0: f32, formants: &[f32], secs: f32) -> Vec<u8> {
        let n = (16000.0 * secs) as usize;
        let mut out = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f32 / 16000.0;
            let env = 0.7 + 0.3 * (2.0 * PI * 3.0 * t).sin();
            let mut s = 0.45 * (2.0 * PI * f0 * t).sin()
                + 0.28 * (2.0 * PI * (f0 * 2.0) * t).sin();
            for (k, &ff) in formants.iter().enumerate() {
                let w = 0.22 / (k as f32 + 1.0);
                s += w * (2.0 * PI * ff * t).sin();
            }
            let sample = (s * env * 0.45 * 32767.0).clamp(-32000.0, 32000.0) as i16;
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    }

    #[test]
    fn distinguishes_five_distinct_voices() {
        let voices = [
            ("Алексей", 105.0, &[320.0, 900.0, 2200.0][..]),
            ("Мария", 245.0, &[480.0, 1450.0, 2900.0][..]),
            ("Дмитрий", 140.0, &[380.0, 1150.0, 2500.0][..]),
            ("Ольга", 290.0, &[550.0, 1850.0, 3300.0][..]),
            ("Игорь", 185.0, &[420.0, 1300.0, 2700.0][..]),
        ];
        let mut store = VoiceprintStore::default();
        for (name, f0, fmt) in &voices {
            let pcm = synth_voice(*f0, fmt, 1.0);
            let m = store.enroll_named_pcm(&pcm, name, false).expect("enroll");
            assert_eq!(m.name, *name);
        }
        assert_eq!(store.speakers.len(), 5);
        for (name, f0, fmt) in &voices {
            let pcm = synth_voice(*f0, fmt, 0.9);
            let m = store.identify_or_enroll_pcm(&pcm, false).expect("match");
            assert_eq!(m.name, *name, "expected {name}, got {} (score={})", m.name, m.score);
        }
    }
}
