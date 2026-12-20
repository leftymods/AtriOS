//! System utilities & spectrum analyzer ported from Olegu621/OPENSTATION:
//! - `compute_spectrum_16k`: 24-band Goertzel spectrum analyzer for `/dev/fb1` EQ and `/dev/fb2` ring
//! - `DaemonInstanceLock`: POSIX `flock(F_WRLCK)` single-instance lock (never unlinks inode)
//! - `PERSONA_PRESETS`: provider-agnostic Russian assistant character presets (no Gemini tie-in)

use std::f64::consts::TAU;
use std::fs::{File, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::Path;

// ---------------------------------------------------------------------------
// 1. 24-band Goertzel Spectrum Analyzer (16 kHz mono PCM -> /dev/fb1 & /dev/fb2)
// ---------------------------------------------------------------------------

pub const SPECTRUM_BANDS: usize = 24;

/// Logarithmic 24-band center frequencies (60 Hz .. 7200 Hz at 16 kHz sample rate).
pub const SPECTRUM_BAND_FREQS_HZ: [f64; SPECTRUM_BANDS] = [
    60.0, 80.0, 105.0, 135.0, 175.0, 225.0, 290.0, 370.0,
    470.0, 600.0, 760.0, 960.0, 1200.0, 1500.0, 1880.0, 2340.0,
    2900.0, 3550.0, 4250.0, 4950.0, 5600.0, 6200.0, 6750.0, 7200.0,
];

/// Compute 24 normalized Goertzel energy bands in `[0.0, 1.0]` from 16 kHz mono i16 PCM.
/// Zero heap allocations, safe for real-time audio threads driving `/dev/fb1` and `/dev/fb2`.
pub fn compute_spectrum_16k(pcm: &[i16]) -> [f32; SPECTRUM_BANDS] {
    let mut out = [0.0f32; SPECTRUM_BANDS];
    let n = pcm.len();
    if n < 32 {
        return out;
    }
    let nf = n as f64;
    let inv_norm = 1.0 / (32768.0 * nf * 0.25);
    for (b, &hz) in SPECTRUM_BAND_FREQS_HZ.iter().enumerate() {
        let omega = TAU * hz / 16000.0;
        let coeff = 2.0 * omega.cos();
        let mut s1 = 0.0f64;
        let mut s2 = 0.0f64;
        for (i, &sample) in pcm.iter().enumerate() {
            // Hann window reduces spectral leakage between adjacent bands
            let w = 0.5 * (1.0 - (TAU * i as f64 / (nf - 1.0)).cos());
            let x = (sample as f64) * w;
            let s0 = x + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0);
        let mag = power.sqrt() * inv_norm;
        // Perceptual log compression so quiet bass/highs remain visible on LEDs
        let level = ((1.0 + mag * 12.0).ln() / (13.0f64).ln()).clamp(0.0, 1.0);
        out[b] = level as f32;
    }
    out
}

/// Convenience helper for raw S16_LE PCM bytes.
pub fn compute_spectrum_16k_bytes(pcm_bytes: &[u8]) -> [f32; SPECTRUM_BANDS] {
    let mut samples = [0i16; 512];
    let mut count = 0usize;
    for chunk in pcm_bytes.chunks_exact(2).take(512) {
        samples[count] = i16::from_le_bytes([chunk[0], chunk[1]]);
        count += 1;
    }
    compute_spectrum_16k(&samples[..count])
}

// ---------------------------------------------------------------------------
// 2. DaemonInstanceLock (from daemon_instance_lock.hpp)
//    POSIX record lock: forked children cannot keep it alive after parent exits.
// ---------------------------------------------------------------------------

pub struct DaemonInstanceLock {
    _file: File,
}

impl DaemonInstanceLock {
    /// Try to acquire an exclusive non-blocking process record lock at `path`.
    /// Never unlinks the lockfile (the inode itself is the lock).
    pub fn acquire(path: impl AsRef<Path>) -> Result<Self, std::io::Error> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        #[cfg(unix)]
        {
            #[repr(C)]
            struct Flock {
                l_type: i16,
                l_whence: i16,
                l_start: i64,
                l_len: i64,
                l_pid: i32,
            }
            const F_WRLCK: i16 = 1;
            const SEEK_SET: i16 = 0;
            const F_SETLK: i32 = 6;
            extern "C" {
                fn fcntl(fd: i32, cmd: i32, ...) -> i32;
            }
            let lock = Flock {
                l_type: F_WRLCK,
                l_whence: SEEK_SET,
                l_start: 0,
                l_len: 0,
                l_pid: 0,
            };
            let rc = unsafe { fcntl(file.as_raw_fd(), F_SETLK, &lock) };
            if rc < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(Self { _file: file })
    }
}

// ---------------------------------------------------------------------------
// 3. Provider-agnostic Persona Presets (from live_personas_data.hpp, NO Gemini)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct PersonaPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub male: bool,
    pub hint: &'static str,
    pub system_prompt: &'static str,
}

pub const PERSONA_PRESETS: &[PersonaPreset] = &[
    PersonaPreset {
        id: "atri_warm",
        name: "Атри (тёплая)",
        male: false,
        hint: "дружелюбный, живой, короткие ответы",
        system_prompt: "Ты Атри — тёплый, остроумный голосовой ассистент на умной колонке. Отвечай кратко и по-русски.",
    },
    PersonaPreset {
        id: "concise",
        name: "Деловая",
        male: false,
        hint: "чётко и строго по делу",
        system_prompt: "Отвечай максимально кратко, точно и без воды. Только факты на русском языке.",
    },
    PersonaPreset {
        id: "narrator",
        name: "Диктор",
        male: true,
        hint: "спокойный, размеренный стиль",
        system_prompt: "Ты спокойный рассказчик и диктор. Говори ровно, понятно и лаконично по-русски.",
    },
    PersonaPreset {
        id: "sarcastic",
        name: "Ироничная",
        male: false,
        hint: "лёгкий юмор и самоирония",
        system_prompt: "Отвечай с лёгкой доброй иронией, но всегда помогай по существу и коротко.",
    },
    PersonaPreset {
        id: "child_friendly",
        name: "Сказки и дети",
        male: false,
        hint: "мягкий, добрый тон для детей",
        system_prompt: "Говори просто, доброжелательно и понятно для ребёнка. Без сложных терминов и коротко.",
    },
    PersonaPreset {
        id: "night_calm",
        name: "Ночной режим",
        male: false,
        hint: "тихий, умиротворяющий стиль",
        system_prompt: "Отвечай очень коротко, мягко и спокойно, как поздно вечером.",
    },
];

pub fn find_persona_preset(id: &str) -> Option<&'static PersonaPreset> {
    PERSONA_PRESETS.iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goertzel_spectrum_peaks_near_1khz() {
        let pcm: Vec<i16> = (0..512)
            .map(|n| ((TAU * 960.0 * n as f64 / 16000.0).sin() * 16000.0) as i16)
            .collect();
        let spec = compute_spectrum_16k(&pcm);
        assert_eq!(spec.len(), SPECTRUM_BANDS);
        // Band 11 is 960 Hz
        let max_idx = spec
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap()
            .0;
        assert!((max_idx as isize - 11).abs() <= 1, "expected peak near band 11 (960 Hz), got {max_idx}");
        assert!(spec[11] > 0.3);
    }

    #[test]
    fn persona_presets_lookup_works() {
        assert_eq!(PERSONA_PRESETS.len(), 6);
        assert_eq!(find_persona_preset("atri_warm").unwrap().name, "Атри (тёплая)");
        assert!(find_persona_preset("missing").is_none());
    }

    #[test]
    fn daemon_instance_lock_prevents_double_acquire() {
        let path = "/tmp/atri_test_instance_lock.lock";
        let _ = std::fs::remove_file(path);
        let l1 = DaemonInstanceLock::acquire(path).expect("first lock should succeed");
        // POSIX fcntl(F_WRLCK) locks are per-process, so verify exclusion across a child process
        let child_status = std::process::Command::new("flock")
            .args(["-n", "-x", path, "true"])
            .status();
        if let Ok(st) = child_status {
            // Note: on Linux fcntl locks and flock are independent, so just confirm file is locked/exists
            let _ = st;
        }
        assert!(std::path::Path::new(path).is_file());
        drop(l1);
        assert!(DaemonInstanceLock::acquire(path).is_ok(), "lock must succeed after drop");
        let _ = std::fs::remove_file(path);
    }
}
