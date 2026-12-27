use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

use crate::bt_control::{is_mac, BT_PAIRED_FILE, SETUP_DONE_FILE};

pub(crate) fn parse_hci0_bdaddr(hciconfig_out: &str) -> Option<[u8; 6]> {
    for line in hciconfig_out.lines() {
        if let Some(rest) = line.split("BD Address:").nth(1) {
            let mac_str = rest.trim().split_whitespace().next()?;
            let parts: Vec<&str> = mac_str.split(':').collect();
            if parts.len() == 6 {
                let mut out = [0u8; 6];
                for (i, part) in parts.iter().enumerate() {
                    out[i] = u8::from_str_radix(part, 16).ok()?;
                }
                return Some(out);
            }
        }
    }
    None
}

pub(crate) fn build_stealth_ble_adv_payload(bdaddr: [u8; 6], wifi_connected: bool, has_paired: bool) -> [u8; 32] {
    // AD1: Flags = 0x04 (BR/EDR Not Supported, NOT LE General/Limited Discoverable -> hidden from phone BT settings!)
    // AD2: Manufacturer Specific Data (0xFF), Company ID 0xA7E1 (LE: E1 A7), Magic "ATRI", ver=1, model=0x53, flags, 6-byte Classic MAC
    let mut flags: u8 = 0;
    if wifi_connected { flags |= 0x01; }
    if has_paired { flags |= 0x02; }
    let ad: [u8; 20] = [
        0x02, 0x01, 0x04,
        0x10, 0xFF, 0xE1, 0xA7,
        b'A', b'T', b'R', b'I',
        0x01, 0x53, flags,
        bdaddr[0], bdaddr[1], bdaddr[2], bdaddr[3], bdaddr[4], bdaddr[5],
    ];
    let mut cmd_data = [0u8; 32];
    cmd_data[0] = ad.len() as u8;
    cmd_data[1..1 + ad.len()].copy_from_slice(&ad);
    cmd_data
}

fn configure_stealth_ble_beacon_once() -> bool {
    let out = match Command::new("hciconfig").arg("hci0").output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        _ => return false,
    };
    if !out.split_whitespace().any(|w| w == "UP") {
        let _ = Command::new("hciconfig").args(["hci0", "up"]).status();
        return false;
    }
    let bdaddr = match parse_hci0_bdaddr(&out) {
        Some(b) => b,
        None => return false,
    };
    // Ensure connectable by MAC (pscan) without making Classic BT visible (no iscan)
    if !out.split_whitespace().any(|w| w == "PSCAN") {
        let _ = Command::new("hciconfig").args(["hci0", "pscan"]).status();
    }
    let wifi_connected = Command::new("ip")
        .args(["-4", "addr", "show", "wlan0"])
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("inet "));
    let has_paired = fs::read_to_string(BT_PAIRED_FILE)
        .ok()
        .is_some_and(|t| t.lines().any(|l| is_mac(l.trim())));

    let payload = build_stealth_ble_adv_payload(bdaddr, wifi_connected, has_paired);
    let mut data_args: Vec<String> = vec!["-i".into(), "hci0".into(), "cmd".into(), "0x08".into(), "0x0008".into()];
    for b in payload {
        data_args.push(format!("{:02x}", b));
    }

    // 1. Disable advertising before updating parameters/data
    let _ = Command::new("hcitool").args(["-i", "hci0", "cmd", "0x08", "0x000a", "00"]).output();
    // 2. Set LE Advertising Parameters: 250ms..400ms, ADV_NONCONN_IND (0x03) -> silent beacon, no BT label shown!
    let _ = Command::new("hcitool")
        .args(["-i", "hci0", "cmd", "0x08", "0x0006", "a0", "01", "80", "02", "03", "00", "00", "00", "00", "00", "00", "00", "00", "07", "00"])
        .output();
    // 3. Set LE Advertising Data (no Local Name, only AtriOS Manufacturer Data)
    let ok_data = Command::new("hcitool")
        .args(&data_args)
        .output()
        .is_ok_and(|o| o.status.success());
    // 4. Enable LE Advertising
    let ok_en = Command::new("hcitool")
        .args(["-i", "hci0", "cmd", "0x08", "0x000a", "01"])
        .output()
        .is_ok_and(|o| o.status.success());
    ok_data && ok_en
}

fn is_initial_setup_done() -> bool {
    if Path::new(SETUP_DONE_FILE).exists() {
        return true;
    }
    if fs::read_to_string(BT_PAIRED_FILE)
        .ok()
        .is_some_and(|t| t.lines().any(|l| is_mac(l.trim())))
    {
        return true;
    }
    let wifi_configured = fs::read_to_string("/etc/wpa_supplicant.conf")
        .ok()
        .is_some_and(|t| t.contains("ssid="));
    if wifi_configured {
        return true;
    }
    let wifi_up = Command::new("ip")
        .args(["-4", "addr", "show", "wlan0"])
        .output()
        .ok()
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("inet "));
    wifi_up
}

pub(crate) fn disable_stealth_ble_beacon() {
    let _ = Command::new("hcitool")
        .args(["-i", "hci0", "cmd", "0x08", "0x000a", "00"])
        .output();
}

pub(crate) fn mark_initial_setup_done() {
    if !Path::new(SETUP_DONE_FILE).exists() {
        let _ = fs::create_dir_all("/var/lib/atrios");
        let _ = fs::write(SETUP_DONE_FILE, b"1
");
    }
    disable_stealth_ble_beacon();
}

pub(crate) fn spawn_stealth_ble_beacon() {
    thread::spawn(|| {
        let mut beacon_active = false;
        let mut logged_disabled = false;
        loop {
            if is_initial_setup_done() {
                if beacon_active || !logged_disabled {
                    disable_stealth_ble_beacon();
                    beacon_active = false;
                    logged_disabled = true;
                    eprintln!("[bt-control] initial setup complete; stealth BLE beacon disabled (say 'Атри, включи блютуз' for BT speaker mode)");
                }
                thread::sleep(Duration::from_secs(60));
                continue;
            }
            logged_disabled = false;
            let ok = configure_stealth_ble_beacon_once();
            if ok && !beacon_active {
                eprintln!("[bt-control] stealth BLE provisioning beacon active for initial setup (hidden from system BT list)");
                beacon_active = true;
            }
            thread::sleep(Duration::from_secs(if ok { 45 } else { 5 }));
        }
    });
}

