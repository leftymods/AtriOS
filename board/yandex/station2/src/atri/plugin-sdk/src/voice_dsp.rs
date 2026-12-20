//! Voice DSP algorithms ported from Olegu621/OPENSTATION (pure Rust, zero extra dependencies):
//! - `QuietSpeech`: non-neural whisper detector (pitch autocorrelation + zero-crossings + HF energy)
//! - `SpeakerClassifier`: local YIN F0 male/female/child classifier with hysteresis
//! - `BargeOnsetWindow`: bounded chronological onset buffer for barge-in speech
//! - `VqeFloorGuard`: 2-window minimum envelope guard preventing noise-floor jumps on quiet syllables
//! - `WakeIdleGate`: adaptive energy gate with 4.4x Gaussian peak-factor and hold window
//! - `RoomMeasurement`: Goertzel 3-tone (100/225/1000 Hz) room acoustics probe

use std::collections::VecDeque;
use std::f64::consts::TAU;

// ---------------------------------------------------------------------------
// 1. QuietSpeech (from quiet_speech.hpp)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct QuietSpeech {
    active: u32,
    voiced: u32,
    unvoiced: u32,
    min_rms: f32,
    max_rms: f32,
}

impl QuietSpeech {
    pub fn new() -> Self {
        Self {
            active: 0,
            voiced: 0,
            unvoiced: 0,
            min_rms: 32768.0,
            max_rms: 0.0,
        }
    }

    /// Observe raw 16 kHz mono S16_LE PCM bytes.
    pub fn observe_bytes(&mut self, pcm_bytes: &[u8], noise_rms: f32) {
        let n = pcm_bytes.len() / 2;
        if n < 320 {
            return;
        }
        let samples: Vec<i16> = pcm_bytes
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        self.observe(&samples, noise_rms);
    }

    /// Observe 16 kHz mono i16 PCM samples in 20 ms (320-sample) frames.
    pub fn observe(&mut self, pcm: &[i16], noise_rms: f32) {
        const FRAME: usize = 320;
        let mut off = 0;
        while off + FRAME <= pcm.len() && self.active < 100 {
            let frame = &pcm[off..off + FRAME];
            let mut power = 0.0f64;
            let mut high = 0.0f64;
            let mut crossings = 0i32;
            for i in 1..FRAME {
                let s = frame[i] as f64;
                let diff = s - frame[i - 1] as f64;
                power += s * s;
                high += diff * diff;
                if (frame[i] < 0) != (frame[i - 1] < 0) {
                    crossings += 1;
                }
            }
            let rms = (power / (FRAME - 1) as f64).sqrt() as f32;
            if rms < (100.0f32).max(noise_rms * 1.6 + 20.0) {
                off += FRAME;
                continue;
            }
            self.active += 1;
            self.min_rms = self.min_rms.min(rms);
            self.max_rms = self.max_rms.max(rms);

            let mut periodicity = 0.0f32;
            // Pitch lags around 75-400 Hz at 16 kHz (step 2 for low CPU cost).
            let mut lag = 40usize;
            while lag <= 212 {
                let mut cross = 0.0f64;
                let mut first = 0.0f64;
                let mut second = 0.0f64;
                let mut i = 0usize;
                while i + lag < FRAME {
                    let x = frame[i] as f64;
                    let y = frame[i + lag] as f64;
                    cross += x * y;
                    first += x * x;
                    second += y * y;
                    i += 2;
                }
                if cross > 0.0 && first > 0.0 && second > 0.0 {
                    let corr = (cross / (first * second).sqrt()) as f32;
                    if corr > periodicity {
                        periodicity = corr;
                    }
                }
                lag += 2;
            }
            if periodicity >= 0.50 {
                self.voiced += 1;
            }
            if periodicity < 0.42 && crossings >= 33 && high > power * 0.28 {
                self.unvoiced += 1;
            }
            off += FRAME;
        }
    }

    pub fn active_frames(&self) -> u32 {
        self.active
    }
    pub fn voiced_frames(&self) -> u32 {
        self.voiced
    }
    pub fn unvoiced_frames(&self) -> u32 {
        self.unvoiced
    }

    pub fn detected(&self) -> bool {
        self.active >= 8
            && self.voiced * 4 <= self.active
            && self.unvoiced * 5 >= self.active * 3
            && self.max_rms >= self.min_rms * 1.28
    }
}

// ---------------------------------------------------------------------------
// 2. VqeFloorGuard (from voice_gain_policy.hpp)
// ---------------------------------------------------------------------------

#[inline]
pub fn vqe_target_rms(sensitivity: f32) -> f32 {
    1600.0 + 1200.0 * sensitivity.clamp(0.1, 1.0)
}

#[inline]
pub fn vqe_max_speech_gain(sensitivity: f32) -> f32 {
    1.80 + 2.80 * sensitivity.clamp(0.1, 1.0)
}

#[inline]
pub fn vqe_idle_gain_cap(sensitivity: f32) -> f32 {
    (1.02 + 0.43 * sensitivity.clamp(0.1, 1.0)).max(1.02)
}

#[inline]
pub fn vqe_speech_trigger(floor: f32, sensitivity: f32) -> f32 {
    floor * (1.28 - sensitivity.clamp(0.1, 1.0) * 0.12) + 6.0
}

#[inline]
pub fn dialogue_activity_threshold(processed_noise: f32) -> f32 {
    (processed_noise * 1.45 + 8.0).max(85.0)
}

#[inline]
pub fn vqe_raw_activity_threshold(raw_noise: f32) -> f32 {
    (raw_noise * 1.65 + 10.0).max(44.0)
}

/// Requires a sustained lower envelope across two 480 ms windows before raising
/// the noise-floor estimate, preventing quiet syllables from drifting the floor up.
#[derive(Debug, Clone, Default)]
pub struct VqeFloorGuard {
    samples: usize,
    minimum: f32,
    previous: f32,
}

impl VqeFloorGuard {
    pub const WINDOW_SAMPLES: usize = 480 * 16; // 480 ms @ 16 kHz

    pub fn observe(
        &mut self,
        rms: f32,
        floor: f32,
        sensitivity: f32,
        count: usize,
        eligible: bool,
    ) -> f32 {
        if !eligible || rms <= vqe_speech_trigger(floor, sensitivity) {
            *self = Self::default();
            return rms;
        }
        self.minimum = if self.samples > 0 {
            self.minimum.min(rms)
        } else {
            rms
        };
        self.samples += count;
        if self.samples >= Self::WINDOW_SAMPLES {
            self.previous = self.minimum;
            self.samples = 0;
        }
        if self.previous <= 0.0 {
            return floor;
        }
        rms.min(1.15 * self.previous.min(self.minimum))
    }
}

// ---------------------------------------------------------------------------
// 3. WakeIdleGate (from wake_word_policy.hpp)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct WakeIdleGate {
    pub stationary_rms: f32,
    pub initialized: bool,
    pub hold_wins: i32,
}

impl WakeIdleGate {
    pub const DEFAULT_WAKE_HOLD_WINS: i32 = 22; // ~700 ms @ 32 ms/window

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn rms_wake_threshold(&self, mic_sensitivity: i32, audio_noise_rms: f32) -> f32 {
        let sens_norm = mic_sensitivity.clamp(10, 100) as f32 / 100.0;
        let ref_rms = if self.initialized {
            self.stationary_rms.clamp(25.0, 800.0)
        } else {
            audio_noise_rms.clamp(25.0, 800.0)
        };
        let ratio = 1.25 - sens_norm * 0.12;
        let margin = 16.0 - sens_norm * 6.0;
        (ref_rms * ratio + margin).max(40.0)
    }

    pub fn should_bypass_vad(
        &mut self,
        rms_i16: f32,
        peak_i16: f32,
        audio_noise_rms: f32,
        mic_sensitivity: i32,
        speaker_playing: bool,
        kws_active: bool,
        hangover_wins: i32,
        command_open: bool,
    ) -> bool {
        if speaker_playing {
            self.hold_wins = 0;
            return false;
        }
        if !self.initialized {
            self.stationary_rms = rms_i16.min(audio_noise_rms.max(rms_i16)).clamp(25.0, 800.0);
            self.initialized = true;
        } else if !kws_active && !command_open {
            if rms_i16 < self.stationary_rms {
                self.stationary_rms = self.stationary_rms * 0.88 + rms_i16 * 0.12;
            } else if rms_i16 <= self.stationary_rms * 1.65 + 15.0 {
                self.stationary_rms = self.stationary_rms * 0.992 + rms_i16 * 0.008;
            }
            self.stationary_rms = self.stationary_rms.clamp(20.0, 900.0);
        }
        if kws_active || hangover_wins > 0 || command_open {
            self.hold_wins = Self::DEFAULT_WAKE_HOLD_WINS;
            return false;
        }
        let wake_thr = self.rms_wake_threshold(mic_sensitivity, audio_noise_rms);
        // 512-sample stationary room noise hits ~3.7-4.0x RMS peaks (Gaussian tail);
        // 4.4x keeps stationary hiss bypassed while soft whispers/plosives wake immediately.
        let peak_thr = (wake_thr * 4.4).max(210.0);
        if rms_i16 > wake_thr || peak_i16 > peak_thr {
            self.hold_wins = Self::DEFAULT_WAKE_HOLD_WINS;
            return false;
        }
        if self.hold_wins > 0 {
            self.hold_wins -= 1;
            return false;
        }
        true
    }
}

// ---------------------------------------------------------------------------
// 4. BargeOnsetWindow (from barge_onset_buffer.hpp)
// ---------------------------------------------------------------------------

pub struct BargeOnsetWindow {
    capacity: usize,
    pcm: Vec<i16>,
    sid: u64,
    epoch: u64,
    last_ms: i64,
    have_frame: bool,
    trimmed: bool,
}

impl BargeOnsetWindow {
    pub const FRAME_SAMPLES: usize = 320; // 20 ms @ 16 kHz
    pub const MAX_CALLBACK_GAP_MS: i64 = 100;

    pub fn new(capacity_samples: usize) -> Self {
        let capacity = capacity_samples.max(Self::FRAME_SAMPLES);
        Self {
            capacity,
            pcm: Vec::with_capacity(capacity),
            sid: 0,
            epoch: 0,
            last_ms: 0,
            have_frame: false,
            trimmed: false,
        }
    }

    /// Returns `true` if the gate temporal score should be reset due to stream/gap discontinuity.
    pub fn begin_frame(&mut self, sid: u64, epoch: u64, now_ms: i64, count: usize) -> bool {
        let changed = self.sid != sid || self.epoch != epoch;
        let gap = self.have_frame
            && (now_ms < self.last_ms || now_ms - self.last_ms > Self::MAX_CALLBACK_GAP_MS);
        let invalid = changed || gap || count != Self::FRAME_SAMPLES;
        if invalid {
            self.reset(sid, epoch);
        }
        if count == Self::FRAME_SAMPLES {
            self.last_ms = now_ms;
            self.have_frame = true;
        }
        invalid
    }

    pub fn observe(&mut self, samples: &[i16], candidate: bool, echo_rejected: bool, score: i32) {
        if samples.len() != Self::FRAME_SAMPLES || echo_rejected || score <= 0 {
            self.clear_window();
            return;
        }
        if self.pcm.is_empty() && !candidate {
            return;
        }
        if self.pcm.len() + samples.len() > self.capacity {
            let trim = self.pcm.len() + samples.len() - self.capacity;
            self.pcm.drain(0..trim);
            self.trimmed = true;
        }
        self.pcm.extend_from_slice(samples);
    }

    pub fn take(&mut self) -> Vec<i16> {
        self.trimmed = false;
        std::mem::replace(&mut self.pcm, Vec::with_capacity(self.capacity))
    }

    pub fn clear_window(&mut self) {
        self.pcm.clear();
        self.trimmed = false;
    }

    pub fn reset(&mut self, sid: u64, epoch: u64) {
        self.clear_window();
        self.sid = sid;
        self.epoch = epoch;
        self.last_ms = 0;
        self.have_frame = false;
    }

    pub fn trimmed(&self) -> bool {
        self.trimmed
    }
    pub fn len(&self) -> usize {
        self.pcm.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pcm.is_empty()
    }
}

// ---------------------------------------------------------------------------
// 5. SpeakerClassifier (from speaker_classifier.hpp — YIN F0)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakerCategory {
    Unknown,
    Male,
    Female,
    Child,
}

impl SpeakerCategory {
    pub fn key(self) -> &'static str {
        match self {
            Self::Male => "male",
            Self::Female => "female",
            Self::Child => "child",
            Self::Unknown => "unknown",
        }
    }

    pub fn label_ru(self) -> &'static str {
        match self {
            Self::Male => "мужской",
            Self::Female => "женский",
            Self::Child => "детский",
            Self::Unknown => "не определён",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SpeakerSnapshot {
    pub category: SpeakerCategory,
    pub pitch_hz: f32,
    pub confidence: f32,
    pub voiced_frames: usize,
    pub updated_ms: i64,
}

impl Default for SpeakerSnapshot {
    fn default() -> Self {
        Self {
            category: SpeakerCategory::Unknown,
            pitch_hz: 0.0,
            confidence: 0.0,
            voiced_frames: 0,
            updated_ms: 0,
        }
    }
}

pub struct SpeakerClassifier {
    ring: [f32; Self::FRAME_TOTAL],
    buf_fill: usize,
    ring_head: usize,
    samples_since_hop: usize,
    last_voiced_ms: i64,
    pitches: VecDeque<f32>,
    clarities: VecDeque<f32>,
    snapshot: SpeakerSnapshot,
}

impl Default for SpeakerClassifier {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeakerClassifier {
    pub const SAMPLE_RATE: f32 = 16000.0;
    pub const WIN: usize = 280;
    pub const TAU_MIN: usize = 34;  // ~470 Hz
    pub const TAU_MAX: usize = 205; // ~78 Hz
    pub const FRAME_TOTAL: usize = Self::WIN + Self::TAU_MAX + 1;
    pub const HOP: usize = 160;
    pub const MIN_VOICED_FRAMES: usize = 6;
    pub const MAX_WINDOW_FRAMES: usize = 40;
    pub const UTTERANCE_GAP_MS: i64 = 1500;

    pub fn new() -> Self {
        Self {
            ring: [0.0; Self::FRAME_TOTAL],
            buf_fill: 0,
            ring_head: 0,
            samples_since_hop: 0,
            last_voiced_ms: 0,
            pitches: VecDeque::with_capacity(Self::MAX_WINDOW_FRAMES),
            clarities: VecDeque::with_capacity(Self::MAX_WINDOW_FRAMES),
            snapshot: SpeakerSnapshot::default(),
        }
    }

    pub fn reset(&mut self) {
        self.buf_fill = 0;
        self.ring_head = 0;
        self.samples_since_hop = 0;
        self.last_voiced_ms = 0;
        self.pitches.clear();
        self.clarities.clear();
        self.snapshot = SpeakerSnapshot::default();
    }

    pub fn classify_pitch(f0_hz: f32, prev: SpeakerCategory) -> SpeakerCategory {
        if !(78.0..=460.0).contains(&f0_hz) {
            return SpeakerCategory::Unknown;
        }
        let male_female = match prev {
            SpeakerCategory::Male => 167.0,
            SpeakerCategory::Female => 157.0,
            _ => 162.0,
        };
        let female_child = match prev {
            SpeakerCategory::Child => 257.0,
            SpeakerCategory::Female => 267.0,
            _ => 262.0,
        };
        if f0_hz < male_female {
            SpeakerCategory::Male
        } else if f0_hz < female_child {
            SpeakerCategory::Female
        } else {
            SpeakerCategory::Child
        }
    }

    pub fn observe(&mut self, samples: &[i16], noise_rms: f32, now_ms: i64) {
        for &s in samples {
            let v = s as f32;
            if self.buf_fill < Self::FRAME_TOTAL {
                self.ring[self.buf_fill] = v;
                self.buf_fill += 1;
            } else {
                self.ring[self.ring_head] = v;
                self.ring_head = (self.ring_head + 1) % Self::FRAME_TOTAL;
            }
            self.samples_since_hop += 1;
            if self.buf_fill == Self::FRAME_TOTAL && self.samples_since_hop >= Self::HOP {
                self.samples_since_hop = 0;
                self.analyze_frame(noise_rms, now_ms);
            }
        }
    }

    pub fn snapshot(&self) -> SpeakerSnapshot {
        self.snapshot
    }

    fn sample_at(&self, idx: usize) -> f32 {
        self.ring[(self.ring_head + idx) % Self::FRAME_TOTAL]
    }

    fn analyze_frame(&mut self, noise_rms: f32, now_ms: i64) {
        let mut w = [0.0f32; Self::FRAME_TOTAL];
        let mut sum = 0.0f64;
        for i in 0..Self::FRAME_TOTAL {
            let v = self.sample_at(i);
            w[i] = v;
            sum += v as f64;
        }
        let mean = (sum / Self::FRAME_TOTAL as f64) as f32;
        for x in &mut w {
            *x -= mean;
        }

        let mut energy = 0.0f64;
        let mut zc = 0i32;
        for i in 0..Self::WIN {
            let x = w[i];
            energy += (x as f64) * (x as f64);
            if i > 0 {
                let prev = w[i - 1];
                if (x >= 0.0 && prev < 0.0) || (x < 0.0 && prev >= 0.0) {
                    zc += 1;
                }
            }
        }
        let rms = (energy / Self::WIN as f64).sqrt() as f32;
        if rms < (140.0f32).max(noise_rms * 1.8) {
            return;
        }
        let zcr = zc as f32 / (Self::WIN - 1) as f32;
        if zcr > 0.34 {
            return;
        }

        // YIN cumulative mean normalized difference (CMND) with first-dip walk
        // and parabolic interpolation for exact OpenStation parity.
        let mut d = [0.0f32; Self::TAU_MAX + 1];
        d[0] = 1.0;
        let mut running = 0.0f32;
        for tau in 1..=Self::TAU_MAX {
            let mut sum = 0.0f32;
            for i in 0..Self::WIN {
                let diff = w[i] - w[i + tau];
                sum += diff * diff;
            }
            running += sum;
            d[tau] = if running > 1e-6 {
                sum * (tau as f32) / running
            } else {
                1.0
            };
        }

        let mut best_tau: Option<usize> = None;
        let mut tau = Self::TAU_MIN;
        while tau < Self::TAU_MAX {
            if d[tau] < 0.16 {
                while tau + 1 <= Self::TAU_MAX && d[tau + 1] < d[tau] {
                    tau += 1;
                }
                best_tau = Some(tau);
                break;
            }
            tau += 1;
        }
        let best_tau = match best_tau {
            Some(t) => t,
            None => {
                let mut min_tau = Self::TAU_MIN;
                for t in (Self::TAU_MIN + 1)..=Self::TAU_MAX {
                    if d[t] < d[min_tau] {
                        min_tau = t;
                    }
                }
                if d[min_tau] >= 0.24 {
                    return;
                }
                let is_local_min = (min_tau == Self::TAU_MIN || d[min_tau] <= d[min_tau - 1])
                    && (min_tau == Self::TAU_MAX || d[min_tau] <= d[min_tau + 1]);
                if !is_local_min {
                    return;
                }
                min_tau
            }
        };
        let min_cmnd = d[best_tau];

        let mut tau_refined = best_tau as f32;
        if best_tau > Self::TAU_MIN && best_tau < Self::TAU_MAX {
            let s0 = d[best_tau - 1];
            let s1 = d[best_tau];
            let s2 = d[best_tau + 1];
            let denom = s0 - 2.0 * s1 + s2;
            if denom > 1e-6 {
                tau_refined += (0.5 * (s0 - s2) / denom).clamp(-0.5, 0.5);
            }
        }

        if self.last_voiced_ms > 0 && now_ms - self.last_voiced_ms > Self::UTTERANCE_GAP_MS {
            self.pitches.clear();
            self.clarities.clear();
        }
        self.last_voiced_ms = now_ms;

        let f0 = Self::SAMPLE_RATE / tau_refined;
        let clarity = (1.0 - min_cmnd).clamp(0.0, 1.0);
        if self.pitches.len() >= Self::MAX_WINDOW_FRAMES {
            self.pitches.pop_front();
            self.clarities.pop_front();
        }
        self.pitches.push_back(f0);
        self.clarities.push_back(clarity);

        if self.pitches.len() >= Self::MIN_VOICED_FRAMES {
            let mut sorted: Vec<f32> = self.pitches.iter().copied().collect();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let median = sorted[sorted.len() / 2];
            let avg_clarity = self.clarities.iter().sum::<f32>() / (self.clarities.len() as f32);
            let category = Self::classify_pitch(median, self.snapshot.category);
            self.snapshot = SpeakerSnapshot {
                category,
                pitch_hz: median,
                confidence: avg_clarity,
                voiced_frames: self.pitches.len(),
                updated_ms: now_ms,
            };
        }
    }
}

// ---------------------------------------------------------------------------
// 6. RoomMeasurement (from room_measurement.hpp — 3-tone Goertzel probe)
// ---------------------------------------------------------------------------

pub struct RoomMeasurement {
    coeff: [f64; 3],
    first: [f64; 3],
    second: [f64; 3],
    count: usize,
    clipped: usize,
    pub band_energy: Vec<[f64; 3]>,
}

impl Default for RoomMeasurement {
    fn default() -> Self {
        Self::new()
    }
}

impl RoomMeasurement {
    pub const SAMPLE_RATE: i32 = 16000;
    pub const WINDOW: usize = 640; // 40 ms
    pub const TONES_HZ: [f64; 3] = [100.0, 225.0, 1000.0];

    pub fn new() -> Self {
        let mut coeff = [0.0; 3];
        for (i, &hz) in Self::TONES_HZ.iter().enumerate() {
            coeff[i] = 2.0 * (TAU * hz / Self::SAMPLE_RATE as f64).cos();
        }
        Self {
            coeff,
            first: [0.0; 3],
            second: [0.0; 3],
            count: 0,
            clipped: 0,
            band_energy: Vec::new(),
        }
    }

    /// Generate the two-burst 3-tone test probe signal (16 kHz mono S16_LE).
    pub fn generate_probe_signal() -> Vec<i16> {
        let mut samples = vec![0i16; 70 * Self::WINDOW];
        for start in [10usize, 40usize] {
            let len = 15 * Self::WINDOW;
            for n in 0..len {
                let ramp = (1.0f64)
                    .min(n as f64 / 240.0)
                    .min((len - 1 - n) as f64 / 240.0);
                let mut val = 0.0;
                for &hz in &Self::TONES_HZ {
                    val += (TAU * hz * n as f64 / Self::SAMPLE_RATE as f64).sin();
                }
                samples[start * Self::WINDOW + n] = (val * 900.0 * ramp) as i16;
            }
        }
        samples
    }

    pub fn feed(&mut self, pcm: &[f32]) {
        for &s in pcm {
            if !s.is_finite() || s.abs() >= 32000.0 {
                self.clipped += 1;
            }
            for b in 0..3 {
                let v = (s as f64) + self.coeff[b] * self.first[b] - self.second[b];
                self.second[b] = self.first[b];
                self.first[b] = v;
            }
            self.count += 1;
            if self.count % Self::WINDOW == 0 {
                let mut e = [0.0; 3];
                for b in 0..3 {
                    let s1 = self.first[b];
                    let s2 = self.second[b];
                    e[b] = s1 * s1 + s2 * s2 - self.coeff[b] * s1 * s2;
                }
                self.band_energy.push(e);
                self.first = [0.0; 3];
                self.second = [0.0; 3];
            }
        }
    }

    pub fn clipped_samples(&self) -> usize {
        self.clipped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vqe_floor_guard_ignores_short_spike() {
        let mut g = VqeFloorGuard::default();
        assert_eq!(g.observe(200.0, 50.0, 0.8, 320, true), 50.0);
        // After two full 480ms windows of elevated stationary level, floor rises gently.
        let mut out = 0.0;
        for _ in 0..50 {
            out = g.observe(200.0, 50.0, 0.8, 320, true);
        }
        assert!(out >= 190.0 && out <= 235.0);
    }

    #[test]
    fn wake_idle_gate_bypasses_flat_hum_and_wakes_on_whisper() {
        let mut gate = WakeIdleGate::default();
        // Flat hum stays bypassed
        assert!(gate.should_bypass_vad(30.0, 90.0, 30.0, 90, false, false, 0, false));
        // Soft whisper wakes immediately
        assert!(!gate.should_bypass_vad(80.0, 260.0, 30.0, 90, false, false, 0, false));
        // Hold window stays active on next quiet inter-syllable frame
        assert!(!gate.should_bypass_vad(30.0, 90.0, 30.0, 90, false, false, 0, false));
    }

    #[test]
    fn barge_onset_window_preserves_and_resets_cleanly() {
        let mut w = BargeOnsetWindow::new(960);
        assert!(w.begin_frame(1, 1, 100, 320));
        let frame = vec![100i16; 320];
        w.observe(&frame, true, false, 2);
        assert_eq!(w.len(), 320);
        assert!(!w.begin_frame(1, 1, 120, 320));
        w.observe(&frame, false, false, 1);
        assert_eq!(w.len(), 640);
        let taken = w.take();
        assert_eq!(taken.len(), 640);
        assert!(w.is_empty());
    }

    #[test]
    fn speaker_classifier_detects_male_and_female_sine() {
        let make_sine = |hz: f32| -> Vec<i16> {
            (0..6000)
                .map(|n| ((TAU * hz as f64 * n as f64 / 16000.0).sin() * 6000.0) as i16)
                .collect()
        };
        let mut clf = SpeakerClassifier::new();
        clf.observe(&make_sine(120.0), 30.0, 1000);
        assert_eq!(clf.snapshot().category, SpeakerCategory::Male);

        clf.reset();
        clf.observe(&make_sine(220.0), 30.0, 1000);
        assert_eq!(clf.snapshot().category, SpeakerCategory::Female);

        clf.reset();
        clf.observe(&make_sine(330.0), 30.0, 1000);
        assert_eq!(clf.snapshot().category, SpeakerCategory::Child);
    }

    #[test]
    fn room_measurement_detects_1khz_probe_peak() {
        let sig = RoomMeasurement::generate_probe_signal();
        let f32_sig: Vec<f32> = sig.iter().map(|&x| x as f32).collect();
        let mut rm = RoomMeasurement::new();
        rm.feed(&f32_sig);
        assert_eq!(rm.band_energy.len(), 70);
        // Active burst window (15) must dwarf silent window (0)
        assert!(rm.band_energy[15][2] > rm.band_energy[0][2] + 1e7);
        assert_eq!(rm.clipped_samples(), 0);
    }
}
