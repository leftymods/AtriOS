#[allow(dead_code)]
#[path = "atrios_runtime/sys.rs"]
mod sys;
#[path = "atrios_runtime/json.rs"]
mod json;
#[path = "atrios_runtime/status.rs"]
mod status;
#[path = "atrios_runtime/https.rs"]
mod https;
#[path = "atrios_runtime/ws.rs"]
mod ws;
#[path = "atrios_runtime/light.rs"]
mod light;
#[cfg(not(atrios_no_display))]
#[path = "atrios_runtime/screend.rs"]
mod screend;
#[path = "atrios_runtime/rotaryd.rs"]
mod rotaryd;
#[path = "atrios_runtime/weather.rs"]
mod weather;
#[path = "atrios_runtime/relay_config.rs"]
mod relay_config;
#[path = "atrios_runtime/alarms.rs"]
mod alarms;
#[path = "atrios_runtime/bt_beacon.rs"]
mod bt_beacon;
#[path = "atrios_runtime/bt_relay.rs"]
mod bt_relay;
#[path = "atrios_runtime/bt_control.rs"]
mod bt_control;
#[path = "atrios_runtime/ota.rs"]
mod ota;
#[path = "atrios_runtime/audio_pipeline.rs"]
mod audio_pipeline;
#[path = "atrios_runtime/music_radio.rs"]
mod music_radio;
#[path = "atrios_runtime/ymusic.rs"]
mod ymusic;
#[path = "atrios_runtime/ynison.rs"]
mod ynison;
#[path = "atrios_runtime/hardware.rs"]
mod hardware;
#[path = "atrios_runtime/supervise.rs"]
mod supervise;
#[allow(dead_code)]
#[path = "atrios_runtime/e2ee.rs"]
mod e2ee;
#[path = "atrios_runtime/dbus.rs"]
mod dbus;
#[path = "atrios_runtime/bt_tools.rs"]
mod bt_tools;
#[path = "atrios_runtime/tools.rs"]
mod tools;

use std::path::Path;

fn applet_name(argv0: &str) -> &str {
    Path::new(argv0)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(argv0)
}

fn runtime_flavor() -> &'static str {
    if cfg!(atrios_flavor_minimal) {
        "minimal"
    } else if cfg!(atrios_flavor_lite) {
        "lite"
    } else {
        "full"
    }
}

fn print_modules_json() {
    let mut applets: Vec<&'static str> = vec!["ntp", "micprobe", "wifi-scan", "hardware", "supervise"];
    if !cfg!(atrios_no_light) { applets.push("light"); }
    if !cfg!(atrios_no_display) { applets.push("screend"); }
    if !cfg!(atrios_no_rotary) { applets.push("rotaryd"); }
    if !cfg!(atrios_no_bluetooth) {
        applets.extend_from_slice(&["bt-control", "bt-agent", "bt-volume-sync", "rtk-bt-bridge", "rtk-bt-init"]);
    }
    if !cfg!(atrios_no_ota) { applets.push("ota"); }
    if !cfg!(atrios_no_ymusic) { applets.push("ymusic"); }
    let list: Vec<String> = applets.iter().map(|a| format!("\"{}\"", a)).collect();
    println!("{{\"flavor\":\"{}\",\"applets\":[{}]}}", runtime_flavor(), list.join(","));
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut applet = args.first().map(|s| applet_name(s)).unwrap_or("atrios-runtime");
    let mut rest: &[String] = if args.len() > 1 { &args[1..] } else { &[] };

    if matches!(applet, "atrios-runtime" | "atrios_runtime") {
        if let Some(first) = rest.first() {
            if matches!(first.as_str(), "--modules" | "modules") {
                print_modules_json();
                std::process::exit(0);
            }
            applet = first.as_str();
            rest = &rest[1..];
        } else {
            eprintln!("Usage: atrios-runtime <modules|light|screend|rotaryd|bt-control|ota|ymusic|ntp|micprobe|bt-agent|bt-volume-sync|rtk-bt-bridge|rtk-bt-init|wifi-scan> [args]");
            std::process::exit(1);
        }
    }

    let code = match applet {
        #[cfg(not(atrios_no_light))]
        "light" => light::run(rest),
        #[cfg(not(atrios_no_display))]
        "screend" => screend::run(rest),
        #[cfg(not(atrios_no_rotary))]
        "rotaryd" => rotaryd::run(rest),
        #[cfg(not(atrios_no_bluetooth))]
        "bt-control" => bt_control::run(rest),
        #[cfg(not(atrios_no_ota))]
        "ota" => ota::run(rest),
        #[cfg(not(atrios_no_ymusic))]
        "ymusic" => ymusic::run(rest),
        "ntp" => tools::run_ntp(rest),
        "micprobe" => tools::run_micprobe(rest),
        #[cfg(not(atrios_no_bluetooth))]
        "bt-agent" => tools::run_bt_agent(rest),
        #[cfg(not(atrios_no_bluetooth))]
        "bt-volume-sync" => tools::run_bt_volume_sync(rest),
        #[cfg(not(atrios_no_bluetooth))]
        "rtk-bt-bridge" => tools::run_rtk_bt_bridge(rest),
        #[cfg(not(atrios_no_bluetooth))]
        "rtk-bt-init" => tools::run_rtk_bt_init(rest),
        "wifi-scan" | "wifi_scan" => tools::run_wifi_scan(rest),
        "hardware" => hardware::run(rest),
        "supervise" => supervise::run(rest),
        "modules" | "--modules" => {
            print_modules_json();
            0
        }
        _ => {
            eprintln!("Applet disabled or unknown in flavor '{}': {applet}", runtime_flavor());
            1
        }
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_station_max_identity_maps_to_canonical_board() {
        assert_eq!(ota::canonical_device_id("station-max"), "yndxsttion53");
        assert_eq!(ota::canonical_device_id("yndxsttion53"), "yndxsttion53");
        assert_eq!(ota::canonical_device_id("other-speaker"), "other-speaker");
    }



    #[test]
    fn json_roundtrip_and_escapes() {
        let j = json::Json::parse(r#"{"a":"привет\n\"Atri\"","b":true,"n":42}"#).unwrap();
        assert_eq!(j.get_str("a"), Some("привет\n\"Atri\""));
        assert_eq!(j.get("b").and_then(|v| v.as_bool()), Some(true));
        assert_eq!(j.get("n").and_then(|v| v.as_i64()), Some(42));
    }







    #[test]
    fn boot_eyes_collapse_completely_before_done() {
        let mut e = light::Eyes::new(0.0);
        e.set_state("boot", None, 0.0);
        // Step through beam, orbit end latch at 2.9s, then open eyes, collapse, done:
        e.render(500.0);
        assert!(!e.boot_done(500.0));
        e.render(2900.0); // oe = 2.90
        e.render(4700.0); // post = 1.80, sub = 1.10 -> open eyes (after double-blink)
        let lit_open: usize = e.pixels.iter().flatten().filter(|&&p| p != 0).count();
        assert!(lit_open > 60, "expected eyes open, got {lit_open} px");
        assert!(!e.boot_done(4700.0));

        // Vertical + horizontal collapse at sub = 1.82 (t = 2900 + 700 + 1820 = 5420)
        e.render(5420.0);
        let lit_slit: usize = e.pixels.iter().flatten().filter(|&&p| p != 0).count();
        assert!(lit_slit < lit_open && lit_slit <= 14, "expected collapsing slit, got {lit_slit}");

        // Completely collapsed (0 pixels lit) at sub = 1.95 (t = 5550) before clock starts
        e.render(5550.0);
        let lit_closed: usize = e.pixels.iter().flatten().filter(|&&p| p != 0).count();
        assert_eq!(lit_closed, 0, "expected eyes fully collapsed to 0 px");
        assert!(!e.boot_done(5550.0));

        // Done at post >= 2.70 (t >= 5600)
        e.render(5650.0);
        assert!(e.boot_done(5650.0));
    }

    #[test]
    fn volume_curves_match_expected_range() {
        assert_eq!(rotaryd::volume_to_raw(0, 255), 0);
        assert_eq!(rotaryd::volume_to_raw(1, 255), 124);
        assert_eq!(rotaryd::volume_to_raw(50, 255), 215);
        assert_eq!(rotaryd::volume_to_raw(100, 255), 255);
        assert_eq!(rotaryd::headphone_volume_to_raw(0), 0);
        assert_eq!(rotaryd::headphone_volume_to_raw(50), 166);
        assert_eq!(rotaryd::headphone_volume_to_raw(100), 196);
        assert!(rotaryd::woofer_volume_to_raw(10, 255) >= rotaryd::volume_to_raw(10, 255));
        assert_eq!(rotaryd::woofer_volume_to_raw(40, 251), rotaryd::volume_to_raw(40, 251) + 10);
        assert_eq!(rotaryd::woofer_volume_to_raw(65, 251), rotaryd::volume_to_raw(65, 251) + 10);
        assert_eq!(rotaryd::woofer_volume_to_raw(100, 251), rotaryd::volume_to_raw(100, 251));
    }

    #[test]
    fn sha256_known_vector() {
        let digest = sys::hex_lower(&sys::sha256_bytes(b"abc"));
        assert_eq!(digest, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }



    #[test]
    fn hardware_manifest_parses_custom_speaker_and_defaults() {
        let def = hardware::HardwareManifest::default();
        assert_eq!(def.board, "yndxsttion53");
        assert!(def.has_display());
        assert_eq!((def.display_width, def.display_height, def.ring_leds), (25, 16, 24));
        assert_eq!((def.amp_tweeter_addr, def.amp_woofer_addr), (0x2a, 0x2b));

        let mini = hardware::HardwareManifest::from_json_str(
            r#"{
              "schema": 1,
              "board": "station-mini",
              "name": "AtriStation Mini",
              "vendor": "yandex",
              "soc": "g12a",
              "dtb": "meson-g12a-station-mini.dtb",
              "display": {"type": "none", "width": 0, "height": 0},
              "led_ring": {"count": 12},
              "audio": {"amp_i2c_bus": 1, "amp_tweeter_addr": "0x2c", "mic_channels": 4},
              "features": {"rotary": false, "als": true, "zigbee": false, "bluetooth": true}
            }"#,
        )
        .unwrap();
        assert_eq!(mini.board, "station-mini");
        assert!(!mini.has_display());
        assert!(mini.has_ring());
        assert_eq!(mini.ring_leds, 12);
        assert_eq!((mini.amp_i2c_bus, mini.amp_tweeter_addr, mini.mic_channels), (1, 0x2c, 4));
        assert!(!mini.has_rotary && !mini.has_zigbee && mini.has_als && mini.has_bt);
    }

    #[test]
    fn supervise_backoff_and_health_json() {
        assert_eq!(supervise::next_backoff_secs(1, 30), 1);
        assert_eq!(supervise::next_backoff_secs(2, 30), 2);
        assert_eq!(supervise::next_backoff_secs(3, 30), 4);
        assert_eq!(supervise::next_backoff_secs(6, 30), 30);
        assert_eq!(supervise::next_backoff_secs(99, 30), 30);

        let entry = supervise::format_health_entry("running", 1234, 2, Some(1), 100, 105);
        assert_eq!(entry.get_str("state"), Some("running"));
        assert_eq!(entry.get("pid").and_then(|v| v.as_i64()), Some(1234));
        assert_eq!(entry.get("restarts").and_then(|v| v.as_i64()), Some(2));
    }

    #[test]
    fn timer_display_renders_digits_and_progress_bar() {
        // 50% remaining on a 5-minute timer -> digits visible + half-lit bottom bar on row 14
        let half = light::render_timer_frame(150, 300, true, false, 200, 2, None);
        let full = light::render_timer_frame(300, 300, true, false, 200, 2, None);
        assert_eq!(half.len(), full.len());
        let bright_half = (1..=23).filter(|&x| half[(14 * 25 + x) * 3] >= 180).count();
        let bright_full = (1..=23).filter(|&x| full[(14 * 25 + x) * 3] >= 180).count();
        assert_eq!(bright_full, 23);
        assert!((10..=13).contains(&bright_half), "expected ~12 bright bar pixels, got {bright_half}");
        // Clock with bottom timer bar on row 15
        let clk = light::render_clock_with_timer_bar("14:25", false, 200, 150, 300);
        let clk_bar = (1..=23).filter(|&x| clk[(15 * 25 + x) * 3] >= 180).count();
        assert!((10..=13).contains(&clk_bar));
    }


    #[test]
    fn hardware_identity_deterministic_and_unique_across_macs() {
        let a1 = hardware::compute_hardware_identity("AA:BB:CC:11:22:33", "11:22:33:44:55:66", "", "sn01");
        let a2 = hardware::compute_hardware_identity("aa:bb:cc:11:22:33", "11:22:33:44:55:66", "", "SN01");
        let b1 = hardware::compute_hardware_identity("AA:BB:CC:11:22:34", "11:22:33:44:55:66", "", "sn01");
        assert_eq!(a1.device_id, a2.device_id);
        assert_eq!(a1.device_key, a2.device_key);
        assert_eq!(a1.hw_hash, a2.hw_hash);
        assert!(a1.device_id.starts_with("atri-"));
        assert_eq!(a1.device_key.len(), 64);
        assert_ne!(a1.device_id, b1.device_id);
        assert_ne!(a1.device_key, b1.device_key);
        // Music icon renders lit pixels
        let heart = light::render_music_icon_frame("like", 200);
        assert!(heart.iter().filter(|&&v| v >= 180).count() > 30);
    }
}
