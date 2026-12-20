//! OpenStation visual policies ported to Rust (NO web UI, NO face_styles.hpp).
//!
//! Covers:
//! - Matrix `/dev/fb1` mode priority & smooth transition policy (from `hw/screen_animation_policy.hpp`).
//! - Ring `/dev/fb2` visual alert patterns for timers, sensors, and events (from `plugins/alerts_logic.hpp`).
//! - Auto-brightness clamping with hysteresis (`autoBrightness`, `minAutoBrightness`, `maxAutoBrightness`).

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// 1. Matrix Screen Mode Priority & Transition Policy
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ScreenMode {
    Idle = 0,
    Clock = 1,
    Visualizer = 2,
    Listening = 3,
    Thinking = 4,
    Speaking = 5,
    Timer = 6,
    Alert = 7,
}

impl ScreenMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ScreenMode::Idle => "idle",
            ScreenMode::Clock => "clock",
            ScreenMode::Visualizer => "visualizer",
            ScreenMode::Listening => "listening",
            ScreenMode::Thinking => "thinking",
            ScreenMode::Speaking => "ai",
            ScreenMode::Timer => "timer",
            ScreenMode::Alert => "alert",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "clock" => ScreenMode::Clock,
            "visualizer" | "music" => ScreenMode::Visualizer,
            "listening" => ScreenMode::Listening,
            "thinking" => ScreenMode::Thinking,
            "ai" | "speaking" => ScreenMode::Speaking,
            "timer" => ScreenMode::Timer,
            "alert" => ScreenMode::Alert,
            _ => ScreenMode::Idle,
        }
    }
}

/// Arbitrates which matrix mode wins when multiple subsystems request `/dev/fb1`.
/// Higher-priority active modes (Alert > Timer > Speaking > Thinking > Listening > Visualizer > Clock)
/// are never overwritten by lower-priority background updates.
pub fn resolve_screen_mode(active_modes: &[ScreenMode]) -> ScreenMode {
    active_modes.iter().copied().max().unwrap_or(ScreenMode::Clock)
}

pub fn can_transition_screen(current: ScreenMode, requested: ScreenMode, force_clear: bool) -> bool {
    if force_clear {
        return true;
    }
    requested >= current
}

// ---------------------------------------------------------------------------
// 2. Ring `/dev/fb2` Visual Alert Patterns (`plugins/alerts_logic.hpp`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertKind {
    TimerDone,
    Alarm,
    DoorOpen,
    MotionNight,
    Reminder,
    NetworkError,
    OtaUpdate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingAlertPattern {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub duration_ms: u32,
    pub pulse_hz_x10: u16, // e.g. 20 = 2.0 Hz
    pub screen_mode: ScreenMode,
}

pub fn alert_pattern(kind: AlertKind) -> RingAlertPattern {
    match kind {
        AlertKind::TimerDone => RingAlertPattern {
            r: 0,
            g: 210,
            b: 130,
            duration_ms: 8_000,
            pulse_hz_x10: 25,
            screen_mode: ScreenMode::Timer,
        },
        AlertKind::Alarm => RingAlertPattern {
            r: 255,
            g: 170,
            b: 0,
            duration_ms: 30_000,
            pulse_hz_x10: 30,
            screen_mode: ScreenMode::Alert,
        },
        AlertKind::DoorOpen => RingAlertPattern {
            r: 255,
            g: 190,
            b: 40,
            duration_ms: 4_000,
            pulse_hz_x10: 20,
            screen_mode: ScreenMode::Alert,
        },
        AlertKind::MotionNight => RingAlertPattern {
            r: 255,
            g: 140,
            b: 60,
            duration_ms: 15_000,
            pulse_hz_x10: 0, // steady soft warm glow
            screen_mode: ScreenMode::Clock,
        },
        AlertKind::Reminder => RingAlertPattern {
            r: 80,
            g: 160,
            b: 255,
            duration_ms: 6_000,
            pulse_hz_x10: 15,
            screen_mode: ScreenMode::Alert,
        },
        AlertKind::NetworkError => RingAlertPattern {
            r: 255,
            g: 60,
            b: 60,
            duration_ms: 3_000,
            pulse_hz_x10: 20,
            screen_mode: ScreenMode::Alert,
        },
        AlertKind::OtaUpdate => RingAlertPattern {
            r: 122,
            g: 90,
            b: 248,
            duration_ms: 10_000,
            pulse_hz_x10: 10,
            screen_mode: ScreenMode::Clock,
        },
    }
}

// ---------------------------------------------------------------------------
// 3. Auto-Brightness Policy with Hysteresis
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoBrightnessConfig {
    pub enabled: bool,
    pub manual_pct: u8,
    pub min_auto_pct: u8,
    pub max_auto_pct: u8,
    pub hysteresis_pct: u8,
}

impl Default for AutoBrightnessConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            manual_pct: 60,
            min_auto_pct: 12,
            max_auto_pct: 90,
            hysteresis_pct: 4,
        }
    }
}

/// Maps normalized ambient light (`0.0` dark .. `1.0` bright) to display/ring brightness
/// with hysteresis so small lux fluctuations never cause visible flicker.
pub fn compute_auto_brightness(
    cfg: AutoBrightnessConfig,
    ambient_norm: f32,
    current_pct: u8,
) -> u8 {
    if !cfg.enabled {
        return cfg.manual_pct.clamp(1, 100);
    }
    let lo = cfg.min_auto_pct.min(cfg.max_auto_pct).clamp(1, 100) as f32;
    let hi = cfg.max_auto_pct.max(cfg.min_auto_pct).clamp(1, 100) as f32;
    let a = ambient_norm.clamp(0.0, 1.0);
    // Gentle gamma curve so dim rooms stay comfortably readable without glaring.
    let target = (lo + (hi - lo) * a.powf(0.8)).round().clamp(lo, hi) as u8;
    if target.abs_diff(current_pct) < cfg.hysteresis_pct {
        current_pct
    } else {
        target
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_mode_priority_prevents_background_overwrite() {
        assert_eq!(
            resolve_screen_mode(&[ScreenMode::Clock, ScreenMode::Visualizer, ScreenMode::Thinking]),
            ScreenMode::Thinking
        );
        assert!(!can_transition_screen(ScreenMode::Speaking, ScreenMode::Clock, false));
        assert!(can_transition_screen(ScreenMode::Speaking, ScreenMode::Clock, true));
        assert!(can_transition_screen(ScreenMode::Listening, ScreenMode::Thinking, false));
    }

    #[test]
    fn alerts_and_auto_brightness_hysteresis() {
        let night = alert_pattern(AlertKind::MotionNight);
        assert_eq!(night.pulse_hz_x10, 0);
        assert_eq!(night.screen_mode, ScreenMode::Clock);

        let cfg = AutoBrightnessConfig::default();
        assert_eq!(compute_auto_brightness(cfg, 0.0, 50), 12);
        assert_eq!(compute_auto_brightness(cfg, 1.0, 50), 90);
        // Small delta within hysteresis stays unchanged
        assert_eq!(compute_auto_brightness(cfg, 0.02, 12), 12);
        // Disabled auto mode returns manual level
        let manual = AutoBrightnessConfig { enabled: false, manual_pct: 42, ..cfg };
        assert_eq!(compute_auto_brightness(manual, 0.0, 90), 42);
    }
}
