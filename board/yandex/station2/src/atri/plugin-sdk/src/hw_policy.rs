//! Hardware policies for Yandex Station Max (YNDX-00053 / 00052 / 0008),
//! ported from Olegu621/OPENSTATION (excluding face_styles.hpp — AtriOS uses its own matrix faces):
//! - SY6045S / TAS5825M amplifier volume curves + smooth quiet low-end night mode
//! - Amlogic TDMIN loopback source selection by board hardware revision
//! - LED ring (`fb4`) backlight silence gating and write hysteresis
//! - RTL8822ES (`88x2es`) SDIO `bSurpriseRemoved` detection & clean reload helper

pub const SY6045S_CHANNEL_UNITY_REG: i32 = 159;
pub const SY6045S_AF_COMP_CHANNEL_REG: i32 = 167;
pub const TAS5825M_ANALOG_UNITY_REG: i32 = 31;
pub const TAS5825M_DIGITAL_UNITY_REG: i32 = 207;

pub const QUIET_FLOOR_DB_MIN: i32 = -48;
pub const QUIET_FLOOR_DB_MAX: i32 = -6;
pub const QUIET_BLEND_PCT_MIN: i32 = 15;
pub const QUIET_BLEND_PCT_MAX: i32 = 100;

#[inline]
pub fn sy6045s_channel_reg_for_volume_tables(flat_curve_active: bool) -> i32 {
    if flat_curve_active {
        SY6045S_CHANNEL_UNITY_REG
    } else {
        SY6045S_AF_COMP_CHANNEL_REG
    }
}

fn interpolate_piecewise(pct: i32, pts: &[(i32, i32)]) -> i32 {
    if pct <= pts[0].0 {
        return pts[0].1;
    }
    let last = pts[pts.len() - 1];
    if pct >= last.0 {
        return last.1;
    }
    for w in pts.windows(2) {
        let (x0, y0) = w[0];
        let (x1, y1) = w[1];
        if pct >= x0 && pct <= x1 {
            let dx = x1 - x0;
            if dx <= 0 {
                return y1;
            }
            let t = (pct - x0) as f64 / dx as f64;
            return (y0 as f64 + t * (y1 - y0) as f64).round() as i32;
        }
    }
    last.1
}

/// Perceptual 0.5 dB-step master register curve (1% = -65.5 dB, 100% = 0.0 dB).
pub fn curve_base_speaker_reg(pct: i32) -> i32 {
    const CURVE: &[(i32, i32)] = &[
        (0, 3),
        (1, 124),
        (2, 134),
        (5, 152),
        (10, 173),
        (20, 185),
        (35, 200),
        (50, 215),
        (70, 232),
        (85, 244),
        (100, 255),
    ];
    interpolate_piecewise(pct.clamp(0, 100), CURVE)
}

pub fn curve_base_headphone_reg(pct: i32) -> i32 {
    const CURVE: &[(i32, i32)] = &[
        (0, 0),
        (1, 86),
        (5, 104),
        (10, 118),
        (20, 134),
        (35, 150),
        (50, 166),
        (70, 181),
        (85, 189),
        (100, 196),
    ];
    interpolate_piecewise(pct.clamp(0, 100), CURVE)
}

#[derive(Debug, Clone, Copy)]
pub struct QuietLowEnd {
    pub enabled: bool,
    pub floor_db: i32,
    pub blend_pct: i32,
}

impl Default for QuietLowEnd {
    fn default() -> Self {
        Self {
            enabled: false,
            floor_db: -24,
            blend_pct: 50,
        }
    }
}

/// Extra attenuation in 0.5 dB register steps (<= 0) for quiet night sliders.
pub fn quiet_low_end_extra_steps(pct: i32, raw: QuietLowEnd) -> i32 {
    if !raw.enabled || pct <= 0 {
        return 0;
    }
    let floor_db = raw.floor_db.clamp(QUIET_FLOOR_DB_MIN, QUIET_FLOOR_DB_MAX);
    let blend_pct = raw.blend_pct.clamp(QUIET_BLEND_PCT_MIN, QUIET_BLEND_PCT_MAX);
    if pct >= blend_pct {
        return 0;
    }
    let span = (blend_pct - 1).max(1) as f64;
    let frac = ((blend_pct - pct) as f64 / span).clamp(0.0, 1.0);
    // Smooth quadratic fade-out into the stock curve at blend_pct.
    let db = (floor_db as f64) * frac * frac;
    (db * 2.0).round() as i32
}

/// On SY6045S the extra attenuation is split between master and Ch1/Ch2 channel volume.
#[inline]
pub fn quiet_master_share_steps(extra_steps: i32, split_to_channels: bool) -> i32 {
    if split_to_channels {
        extra_steps / 2
    } else {
        extra_steps
    }
}

#[inline]
pub fn quiet_channel_share_steps(extra_steps: i32, split_to_channels: bool) -> i32 {
    if split_to_channels {
        extra_steps - extra_steps / 2
    } else {
        0
    }
}

/// Speaker level at `pct` relative to full scale in dB (stock curve + quiet low end, no trims).
#[inline]
pub fn speaker_level_db(pct: i32, q: QuietLowEnd) -> f64 {
    if pct <= 0 {
        return -127.5;
    }
    (curve_base_speaker_reg(pct) - 255) as f64 * 0.5 + quiet_low_end_extra_steps(pct, q) as f64 * 0.5
}

pub fn compute_amp_curve_regs(
    pct: i32,
    woofer_trim: i32,
    tweeters_trim: i32,
    headphone_trim: i32,
    extra_spk_steps: i32,
    extra_hp_steps: i32,
) -> (i32, i32, i32) {
    let p = pct.clamp(0, 100);
    if p <= 0 {
        return (3, 3, 0);
    }
    let base_spk = curve_base_speaker_reg(p) + extra_spk_steps.min(0);
    let base_hp = curve_base_headphone_reg(p) + extra_hp_steps.min(0);
    let woo = (base_spk + woofer_trim.clamp(-40, 40)).clamp(3, 255);
    let twe = (base_spk + tweeters_trim.clamp(-40, 40)).clamp(3, 255);
    let hp = (base_hp + headphone_trim.clamp(-40, 40)).clamp(1, 255);
    (woo, twe, hp)
}

// ---------------------------------------------------------------------------
// ALSA TDMIN loopback source selection (from alsa_mixer_policy.hpp)
// ---------------------------------------------------------------------------

#[inline]
pub fn loopback_source_for_revision(hdmi_on: bool, hw_revision: i32) -> &'static str {
    if hdmi_on {
        "TDMOUT_C"
    } else if hw_revision >= 5 {
        "TDMOUT_B"
    } else {
        "TDMOUT_A"
    }
}

// ---------------------------------------------------------------------------
// LED ring (`fb4`) backlight policy (from led_ring_policy.hpp)
// ---------------------------------------------------------------------------

pub fn parse_ambient_lux(raw: &str) -> Option<f64> {
    let v: f64 = raw.trim().parse().ok()?;
    if v.is_finite() && v >= 0.0 {
        Some(v)
    } else {
        None
    }
}

pub fn effective_ring_backlight(
    mode: &str,
    override_visual: bool,
    muted: bool,
    peak_spectrum: f32,
    target_bl: i32,
) -> i32 {
    if override_visual {
        return target_bl.clamp(0, 255);
    }
    if mode == "off" {
        return 0;
    }
    if (mode == "music" || mode == "voice") && !muted && peak_spectrum < 0.015 {
        return 0;
    }
    target_bl.clamp(0, 255)
}

pub fn should_write_ring_backlight(last_bl: i32, next_bl: i32) -> bool {
    if last_bl < 0 {
        return true;
    }
    if (next_bl == 0) != (last_bl == 0) {
        return true;
    }
    (next_bl - last_bl).abs() >= 2
}

#[inline]
pub fn ring_music_band_level(band: f32) -> f32 {
    let clamped = band.clamp(0.0, 1.0);
    if clamped < 0.015 {
        0.0
    } else {
        clamped
    }
}

// ---------------------------------------------------------------------------
// RTL8822ES (88x2es) SDIO self-heal policy (from rtw_sdio_heal.hpp)
// ---------------------------------------------------------------------------

pub const RTW_SURPRISE_REMOVED_MARKER: &str = "bSurpriseRemoved";
pub const RTW_MAX_HEALS_PER_BOOT: i32 = 2;

pub fn last_rtw_surprise_removal_ts(klog: &str) -> f64 {
    let Some(pos) = klog.rfind(RTW_SURPRISE_REMOVED_MARKER) else {
        return -1.0;
    };
    let line_start = klog[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = &klog[line_start..pos];
    let Some(lb) = line.find('[') else {
        return 0.0;
    };
    let rest = line[lb + 1..].trim_start();
    let num_end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    if num_end == 0 {
        return 0.0;
    }
    rest[..num_end].parse::<f64>().unwrap_or(0.0).max(0.0)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RtwHealInputs {
    pub realtek_chip: bool,
    pub driver_loaded: bool,
    pub wlan0_present: bool,
    pub wlan0_up: bool,
    pub last_surprise_ts: f64,
    pub healed_at_ts: f64,
    pub heals_done: i32,
}

pub fn rtw_sdio_needs_heal(input: RtwHealInputs, max_heals: i32) -> bool {
    if !input.realtek_chip || !input.driver_loaded {
        return false;
    }
    if input.heals_done >= max_heals {
        return false;
    }
    if input.wlan0_present && input.wlan0_up {
        return false;
    }
    if input.last_surprise_ts < 0.0 {
        return false;
    }
    if input.healed_at_ts >= 0.0 && input.last_surprise_ts <= input.healed_at_ts {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sy6045s_curve_is_monotonic_and_quiet_low_end_fades() {
        assert_eq!(curve_base_speaker_reg(0), 3);
        assert_eq!(curve_base_speaker_reg(1), 124);
        assert_eq!(curve_base_speaker_reg(100), 255);
        for p in 1..100 {
            assert!(curve_base_speaker_reg(p) <= curve_base_speaker_reg(p + 1));
        }
        let q = QuietLowEnd {
            enabled: true,
            floor_db: -24,
            blend_pct: 50,
        };
        assert!(quiet_low_end_extra_steps(1, q) == -48);
        assert_eq!(quiet_low_end_extra_steps(50, q), 0);
        assert_eq!(quiet_low_end_extra_steps(80, q), 0);
    }

    #[test]
    fn loopback_source_matches_revision_and_hdmi() {
        assert_eq!(loopback_source_for_revision(true, 5), "TDMOUT_C");
        assert_eq!(loopback_source_for_revision(false, 5), "TDMOUT_B");
        assert_eq!(loopback_source_for_revision(false, 4), "TDMOUT_A");
    }

    #[test]
    fn led_ring_policy_gates_silence_and_hysteresis() {
        assert_eq!(effective_ring_backlight("off", false, false, 1.0, 200), 0);
        assert_eq!(effective_ring_backlight("music", false, false, 0.01, 200), 0);
        assert_eq!(effective_ring_backlight("music", false, false, 0.2, 200), 200);
        assert!(!should_write_ring_backlight(100, 101));
        assert!(should_write_ring_backlight(100, 102));
        assert!(should_write_ring_backlight(1, 0));
    }

    #[test]
    fn rtw_sdio_heal_parses_amlogic_timestamp() {
        let klog = "<3>[   28.889025@3] RTW: ERROR sdio_io: bSurpriseRemoved\n";
        let ts = last_rtw_surprise_removal_ts(klog);
        assert!((ts - 28.889025).abs() < 1e-5);
        assert!(rtw_sdio_needs_heal(
            RtwHealInputs {
                realtek_chip: true,
                driver_loaded: true,
                wlan0_present: true,
                wlan0_up: false,
                last_surprise_ts: ts,
                healed_at_ts: -1.0,
                heals_done: 0,
            },
            RTW_MAX_HEALS_PER_BOOT
        ));
    }
}
