//! Unified AtriOS speaker hardware & media control helpers shared across plugins.

use std::os::unix::net::UnixDatagram;
use std::process::{Command, Stdio};

pub fn spawn_reaped(program: &str, args: &[&str]) {
    if let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

pub fn set_volume_pct(pct: i32) {
    let clamped = pct.clamp(0, 100).to_string();
    spawn_reaped("/usr/lib/atrios/audio", &["volume", &clamped]);
}

pub fn adjust_volume_delta(delta: i32) {
    let cur = std::fs::read_to_string("/var/lib/atrios/volume")
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(50);
    set_volume_pct(cur + delta.clamp(-50, 50));
}

pub fn control_ymusic(args: &[&str]) {
    spawn_reaped("/usr/lib/atrios/ymusic", args);
}

pub fn control_bluetooth(enable: bool) {
    std::thread::spawn(move || {
        if !enable {
            if let Ok(sock) = UnixDatagram::unbound() {
                let _ = sock.send_to(b"pause", "/var/run/atrios/bt_cmd.sock");
            }
        }
        let action = if enable { "on" } else { "off" };
        let ok = Command::new("/usr/lib/atrios/wireless")
            .args(["bt", "speaker", action])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if enable && ok {
            let _ = Command::new("/usr/lib/atrios/wireless")
                .args(["bt", "pair", "120"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        } else if !enable && ok {
            let _ = Command::new("/usr/lib/atrios/wireless")
                .args(["bt", "hide"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    });
}
