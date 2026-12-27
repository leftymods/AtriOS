use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::os::raw::c_int;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crate::dbus::{
    dbus_bluealsa_pcms, dbus_bluez_transports, dbus_enc_str, DbusConn,
};
use crate::sys::{
    atomic_write_bytes, now_unix_secs, recv_or_read,
    cfmakeraw, close, grantpt, ioctl, poll, posix_openpt, ptsname_r, signal, tcflush, tcgetattr,
    tcsetattr, unlockpt, write_fd, PollFd, Termios, B115200, B3000000, CLOCAL, CREAD, CRTSCTS,
    CS8, HCIUARTSETPROTO, PARENB, PARODD, POLLIN, SIGINT, SIGTERM, TCIOFLUSH, TCSANOW, TIOCSETD,
    VMIN, VTIME,
};

// =====================================================================
// 4. BT-AGENT
// =====================================================================
pub fn run_bt_agent(_args: &[String]) -> i32 {
    let Ok(mut conn) = DbusConn::connect() else {
        eprintln!("[bt-agent] Failed connecting to system D-Bus");
        return 1;
    };
    let mut b1 = Vec::new();
    dbus_enc_str(&mut b1, "/atrios/agent");
    dbus_enc_str(&mut b1, "NoInputNoOutput");
    let _ = conn.call("/org/bluez", "org.bluez", "org.bluez.AgentManager1", "RegisterAgent", Some("os"), &b1);

    let mut b2 = Vec::new();
    dbus_enc_str(&mut b2, "/atrios/agent");
    let _ = conn.call("/org/bluez", "org.bluez", "org.bluez.AgentManager1", "RequestDefaultAgent", Some("o"), &b2);
    println!("[bt-agent] Agent running and auto-accepting pairing...");

    let fd = conn.sock.as_raw_fd();
    loop {
        let mut pfd = PollFd { fd, events: POLLIN, revents: 0 };
        let rc = unsafe { poll(&mut pfd, 1, 5000) };
        if rc > 0 && (pfd.revents & POLLIN) != 0 {
            let Ok(msg) = conn.read_msg() else { break };
            if msg.mtype == 1 {
                let sender = if msg.sender.is_empty() { "org.bluez".into() } else { msg.sender };
                println!("[bt-agent] Auto-confirming {} from {}", msg.member, sender);
                conn.send_method_return(&sender, msg.serial);
                if msg.body.len() >= 5 {
                    let plen = u32::from_le_bytes(msg.body[0..4].try_into().unwrap()) as usize;
                    if plen > 0 && 4 + plen <= msg.body.len() {
                        let dev_path = String::from_utf8_lossy(&msg.body[4..4 + plen]).into_owned();
                        if dev_path.starts_with("/org/bluez/") && dev_path.contains("/dev_") {
                            println!("[bt-agent] Trusting {dev_path}");
                            conn.set_prop_bool(&dev_path, "org.bluez", "org.freedesktop.DBus.Properties", "Trusted", true);
                        }
                    }
                }
            }
        }
    }
    0
}

// =====================================================================
// 5. BT-VOLUME-SYNC
// =====================================================================
#[allow(dead_code)]
fn bt_vol_to_raw(pct: i32, max_val: i32) -> i32 {
    let pct = pct.clamp(0, 100);
    if pct <= 0 { return 0; }
    if pct >= 100 { return max_val; }
    let max_db = (max_val as f64) * 0.5 - 12.0;
    let db = -max_db * (1.0 - (pct as f64 / 100.0).sqrt());
    (((max_val as f64) + 2.0 * db).round() as i32).clamp(1, max_val)
}

fn bt_apply_hw_volume(pct: i32) {
    const STATE_FILE: &str = "/var/lib/atrios/volume";
    let r255 = crate::rotaryd::volume_to_raw(pct, crate::rotaryd::SPEAKER_MAX_RAW);
    let rwfr = crate::rotaryd::woofer_volume_to_raw(pct, crate::rotaryd::SPEAKER_MAX_RAW);
    let rhp = crate::rotaryd::volume_to_raw(pct, 191);
    let sw = if pct <= 0 { 0 } else { 1 };
    let msw = if pct <= 0 { 0 } else { 3 };
    let batch = format!(
        "cset name='Woofer Master Playback Volume' {rwfr}\n\
         cset name='Tweeters Master Playback Volume' {r255}\n\
         cset name='Headphone DAC Playback Volume' {rhp}\n\
         cset name='Woofer Master Playback Switch' {msw}\n\
         cset name='Tweeters Master Playback Switch' {msw}\n\
         cset name='Headphone Headphone Switch' {sw}\n\
         cset name='Audio Out Sink' 1\n\
         cset name='Woofer Ch1 Playback Switch' 1\n\
         cset name='Woofer Ch2 Playback Switch' 1\n\
         cset name='Tweeters Ch1 Playback Switch' 1\n\
         cset name='Tweeters Ch2 Playback Switch' 1\n\
         cset name='Woofer Ch1 Playback Volume' 159\n\
         cset name='Woofer Ch2 Playback Volume' 159\n\
         cset name='Tweeters Ch1 Playback Volume' 159\n\
         cset name='Tweeters Ch2 Playback Volume' 159\n\
         cset name='SPK mute' 0\n"
    );
    if let Ok(mut child) = Command::new("amixer")
        .args(["-c", "AMLAUGESOUND", "-q", "-s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        if let Some(mut sin) = child.stdin.take() {
            let _ = sin.write_all(batch.as_bytes());
        }
        let _ = child.wait();
    }
    let _ = atomic_write_bytes(Path::new(STATE_FILE), format!("{pct}\n").as_bytes(), 0o644, false);
}

pub fn run_bt_volume_sync(_args: &[String]) -> i32 {
    const STATE_FILE: &str = "/var/lib/atrios/volume";
    let read_vol = || -> i32 {
        fs::read_to_string(STATE_FILE)
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .map(|v| v.clamp(0, 100))
            .unwrap_or(60)
    };

    let init_vol = read_vol();
    bt_apply_hw_volume(init_vol);

    let shared = std::sync::Arc::new(std::sync::Mutex::new((init_vol, 0.0f64, String::new())));
    let s1 = std::sync::Arc::clone(&shared);
    thread::spawn(move || loop {
        if let Ok(mut child) = Command::new("dbus-monitor")
            .args(["--system", "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged'"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(out) = child.stdout.take() {
                let mut reader = std::io::BufReader::new(out);
                let mut line = String::new();
                let mut in_vol = false;
                while std::io::BufRead::read_line(&mut reader, &mut line).unwrap_or(0) > 0 {
                    let tr = line.trim();
                    if tr.contains("string \"Volume\"") {
                        in_vol = true;
                    } else if in_vol && tr.contains("uint16") {
                        if let Some(val) = tr.split_whitespace().last().and_then(|x| x.parse::<i32>().ok()) {
                            let pct = if val > 127 {
                                ((((val >> 8) & 0xff) as f64) * 100.0 / 127.0).round() as i32
                            } else {
                                ((val as f64) * 100.0 / 127.0).round() as i32
                            };
                            let mut g = s1.lock().unwrap();
                            let now = now_unix_secs();
                            if (pct - g.0).abs() > 1 && !(g.2 == "station" && now - g.1 < 0.6) {
                                g.0 = pct;
                                g.1 = now;
                                g.2 = "phone".into();
                                drop(g);
                                bt_apply_hw_volume(pct);
                            }
                        }
                        in_vol = false;
                    }
                    line.clear();
                }
            }
            let _ = child.wait();
        }
        thread::sleep(Duration::from_secs(2));
    });

    let s2 = std::sync::Arc::clone(&shared);
    thread::spawn(move || {
        let mut last_mt = fs::metadata(STATE_FILE).and_then(|m| m.modified()).ok();
        loop {
            if let Ok(mt) = fs::metadata(STATE_FILE).and_then(|m| m.modified()) {
                if Some(mt) != last_mt {
                    last_mt = Some(mt);
                    let pct = read_vol();
                    let update = {
                        let mut g = s2.lock().unwrap();
                        let now = now_unix_secs();
                        if (pct - g.0).abs() > 1 && !(g.2 == "phone" && now - g.1 < 0.6) {
                            g.0 = pct;
                            g.1 = now;
                            g.2 = "station".into();
                            true
                        } else {
                            false
                        }
                    };
                    if update {
                        let val127 = ((pct as f64) * 127.0 / 100.0).round() as u16;
                        let val16 = (val127 << 8) | val127;
                        if let Ok(mut conn) = DbusConn::connect() {
                            for tp in dbus_bluez_transports() {
                                conn.set_prop_u16(&tp, "org.bluez", "org.bluez.MediaTransport1", "Volume", val127);
                            }
                            for pp in dbus_bluealsa_pcms() {
                                conn.set_prop_u16(&pp, "org.bluealsa", "org.bluealsa.PCM1", "Volume", val16);
                            }
                        }
                    }
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
    });

    let mut last_bt: Option<&'static str> = None;
    loop {
        let is_active = if dbus_bluealsa_pcms().is_empty() { "0" } else { "1" };
        if Some(is_active) != last_bt {
            let _ = atomic_write_bytes(Path::new("/var/run/atrios/bt_active"), is_active.as_bytes(), 0o644, false);
            last_bt = Some(is_active);
        }
        thread::sleep(Duration::from_secs(1));
    }
}

// =====================================================================
// 6. RTK-BT-BRIDGE & RTK-BT-INIT (Realtek H4 / H5 SLIP)
// =====================================================================
static BRIDGE_RUNNING: AtomicBool = AtomicBool::new(true);
extern "C" fn on_bridge_sig(_sig: c_int) {
    BRIDGE_RUNNING.store(false, Ordering::SeqCst);
}

fn crc16_x25(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0x8408 } else { crc >> 1 };
        }
    }
    crc
}

fn bitrev16(val: u16) -> u16 {
    val.reverse_bits()
}

fn slip_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 8);
    out.push(0xC0);
    for &b in data {
        if b == 0xC0 {
            out.extend_from_slice(&[0xDB, 0xDC]);
        } else if b == 0xDB {
            out.extend_from_slice(&[0xDB, 0xDD]);
        } else {
            out.push(b);
        }
    }
    out.push(0xC0);
    out
}

fn slip_decode(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == 0xDB && i + 1 < raw.len() {
            match raw[i + 1] {
                0xDC => out.push(0xC0),
                0xDD => out.push(0xDB),
                x => out.push(x),
            }
            i += 2;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    out
}

fn h5_frame(ptype: u8, payload: &[u8], seq: u8, ack: u8, reliable: bool, use_crc: bool) -> Vec<u8> {
    let mut b0 = (seq & 7) | ((ack & 7) << 3) | if reliable { 0x80 } else { 0 };
    if use_crc && (ptype == 1 || ptype == 2) {
        b0 |= 0x40;
    }
    let plen = payload.len();
    let b1 = (ptype & 0x0F) | (((plen & 0x0F) as u8) << 4);
    let b2 = ((plen >> 4) & 0xFF) as u8;
    let b3 = !b0.wrapping_add(b1).wrapping_add(b2);
    let mut raw = Vec::with_capacity(6 + plen);
    raw.extend_from_slice(&[b0, b1, b2, b3]);
    raw.extend_from_slice(payload);
    if b0 & 0x40 != 0 {
        let crc = bitrev16(crc16_x25(&raw));
        raw.push((crc >> 8) as u8);
        raw.push((crc & 0xFF) as u8);
    }
    slip_encode(&raw)
}

fn config_uart(fd: c_int, baud: u32, parity_even: bool, rtscts: bool) -> bool {
    let mut t = unsafe { std::mem::zeroed::<Termios>() };
    if unsafe { tcgetattr(fd, &mut t) } != 0 {
        return false;
    }
    let mut cflag = CS8 | CREAD | CLOCAL | baud;
    if rtscts { cflag |= CRTSCTS; }
    if parity_even { cflag |= PARENB; cflag &= !PARODD; }
    t.c_iflag = 0;
    t.c_oflag = 0;
    t.c_lflag = 0;
    t.c_cflag = cflag;
    t.c_ispeed = baud;
    t.c_ospeed = baud;
    t.c_cc[VMIN] = 0;
    t.c_cc[VTIME] = 0;
    unsafe {
        if tcsetattr(fd, TCSANOW, &t) != 0 {
            return false;
        }
        tcflush(fd, TCIOFLUSH);
    }
    true
}

pub fn run_rtk_bt_bridge(_args: &[String]) -> i32 {
    unsafe {
        signal(SIGTERM, on_bridge_sig as *const () as usize);
        signal(SIGINT, on_bridge_sig as *const () as usize);
    }
    let _ = fs::write("/var/run/rtk-bt-bridge.pid", format!("{}\n", std::process::id()));
    let uart_dev = ["/dev/ttyAML1", "/dev/ttyAML2", "/dev/ttyS1"]
        .into_iter()
        .find(|p| Path::new(p).exists())
        .unwrap_or("/dev/ttyAML1");

    let hw_reset = || {
        for pin in [493, 494] {
            if !Path::new(&format!("/sys/class/gpio/gpio{pin}")).exists() {
                let _ = fs::write("/sys/class/gpio/export", pin.to_string());
                let _ = fs::write(format!("/sys/class/gpio/gpio{pin}/direction"), "out");
            }
        }
        if Path::new("/sys/class/gpio/gpio493/value").exists() {
            let _ = fs::write("/sys/class/gpio/gpio493/value", "0");
            let _ = fs::write("/sys/class/gpio/gpio494/value", "0");
            thread::sleep(Duration::from_millis(500));
            let _ = fs::write("/sys/class/gpio/gpio493/value", "1");
            thread::sleep(Duration::from_millis(200));
            let _ = fs::write("/sys/class/gpio/gpio494/value", "1");
            thread::sleep(Duration::from_millis(500));
        }
    };

    println!("[rtk-bt-bridge] Resetting RTL8822CS module on {uart_dev}...");
    hw_reset();
    let ok = Command::new("/usr/bin/rtk_hciattach")
        .args(["-s", "115200", uart_dev, "rtk_h5"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        hw_reset();
        let _ = Command::new("/usr/bin/rtk_hciattach")
            .args(["-s", "115200", uart_dev, "rtk_h5"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    let Ok(uart_f) = OpenOptions::new().read(true).write(true).custom_flags(0o4400).open(uart_dev) else {
        eprintln!("[rtk-bt-bridge] Cannot open {uart_dev}");
        return 1;
    };
    let uart_fd = uart_f.as_raw_fd();
    config_uart(uart_fd, B3000000, true, true);

    let master_fd = unsafe { posix_openpt(0o402) };
    if master_fd < 0 || unsafe { grantpt(master_fd) } != 0 || unsafe { unlockpt(master_fd) } != 0 {
        eprintln!("[rtk-bt-bridge] posix_openpt failed");
        return 1;
    }
    let mut name_buf = [0 as std::os::raw::c_char; 128];
    if unsafe { ptsname_r(master_fd, name_buf.as_mut_ptr(), name_buf.len()) } != 0 {
        return 1;
    }
    let slave_name = unsafe { std::ffi::CStr::from_ptr(name_buf.as_ptr()).to_string_lossy().into_owned() };
    let Ok(slave_f) = OpenOptions::new().read(true).write(true).custom_flags(0o400).open(&slave_name) else {
        return 1;
    };
    let slave_fd = slave_f.as_raw_fd();
    unsafe {
        let mut t = std::mem::zeroed::<Termios>();
        tcgetattr(master_fd, &mut t);
        cfmakeraw(&mut t);
        tcsetattr(master_fd, TCSANOW, &t);
        tcgetattr(slave_fd, &mut t);
        cfmakeraw(&mut t);
        tcsetattr(slave_fd, TCSANOW, &t);
        let ldisc: c_int = 15;
        ioctl(slave_fd, TIOCSETD, &ldisc as *const c_int);
        ioctl(slave_fd, HCIUARTSETPROTO, 0usize);
    }
    println!("[rtk-bt-bridge] Bridge operational: Kernel H4 <-> Realtek H5 UART.");

    let mut tx_seq = 0u8;
    let mut rx_seq = 0u8;
    let mut uart_rx: Vec<u8> = Vec::new();
    let mut master_rx: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 2048];

    while BRIDGE_RUNNING.load(Ordering::SeqCst) {
        let mut pfds = [
            PollFd { fd: uart_fd, events: POLLIN, revents: 0 },
            PollFd { fd: master_fd, events: POLLIN, revents: 0 },
        ];
        unsafe { poll(pfds.as_mut_ptr(), 2, 500) };

        if pfds[0].revents & POLLIN != 0 {
            let n = recv_or_read(uart_fd, &mut tmp);
            if n <= 0 { break; }
            uart_rx.extend_from_slice(&tmp[..n as usize]);
            while let Some(idx) = uart_rx.iter().position(|&b| b == 0xC0) {
                let raw_pkt: Vec<u8> = uart_rx.drain(..=idx).collect();
                if idx == 0 { continue; }
                let dec = slip_decode(&raw_pkt[..idx]);
                if dec.len() < 4 || dec[0].wrapping_add(dec[1]).wrapping_add(dec[2]).wrapping_add(dec[3]) != 0xFF {
                    continue;
                }
                let plen = (((dec[1] >> 4) & 0x0F) as usize) | ((dec[2] as usize) << 4);
                let ptype = dec[1] & 0x0F;
                let has_crc = dec[0] & 0x40 != 0;
                if dec.len() < 4 + plen + if has_crc { 2 } else { 0 } {
                    continue;
                }
                if has_crc {
                    let calc = bitrev16(crc16_x25(&dec[..4 + plen]));
                    let got = ((dec[4 + plen] as u16) << 8) | (dec[4 + plen + 1] as u16);
                    if calc != got { continue; }
                }
                let payload = &dec[4..4 + plen];
                if dec[0] & 0x80 != 0 {
                    let pseq = dec[0] & 7;
                    if pseq != rx_seq {
                        write_fd(uart_fd, &h5_frame(0, &[], 0, rx_seq, false, false));
                        continue;
                    }
                    rx_seq = (rx_seq + 1) & 7;
                    write_fd(uart_fd, &h5_frame(0, &[], 0, rx_seq, false, false));
                }
                if ptype == 0x0F {
                    if payload.starts_with(&[0x05, 0xFA]) {
                        write_fd(uart_fd, &h5_frame(0x0F, &[0x06, 0xF9], 0, 0, false, false));
                    }
                    continue;
                }
                if matches!(ptype, 2 | 3 | 4) {
                    let mut out = Vec::with_capacity(1 + payload.len());
                    out.push(ptype);
                    out.extend_from_slice(payload);
                    write_fd(master_fd, &out);
                }
            }
        }

        if pfds[1].revents & POLLIN != 0 {
            let n = recv_or_read(master_fd, &mut tmp);
            if n <= 0 { break; }
            master_rx.extend_from_slice(&tmp[..n as usize]);
            while master_rx.len() >= 3 {
                let ptype = master_rx[0];
                let total = match ptype {
                    1 | 3 if master_rx.len() >= 4 => 4 + (master_rx[3] as usize),
                    2 if master_rx.len() >= 5 => 5 + (u16::from_le_bytes([master_rx[3], master_rx[4]]) as usize),
                    1..=3 => break,
                    _ => {
                        master_rx.remove(0);
                        continue;
                    }
                };
                if master_rx.len() < total { break; }
                let payload: Vec<u8> = master_rx.drain(..total).skip(1).collect();
                let pkt = h5_frame(ptype, &payload, tx_seq, rx_seq, true, true);
                tx_seq = (tx_seq + 1) & 7;
                write_fd(uart_fd, &pkt);
            }
        }
    }
    unsafe { close(master_fd); }
    let _ = fs::remove_file("/var/run/rtk-bt-bridge.pid");
    0
}

pub fn run_rtk_bt_init(args: &[String]) -> i32 {
    const STATE: &str = "/tmp/atrios_bt_state";
    const FW: &str = "/lib/firmware/rtlbt/rtl8822cs_fw";
    const CFG: &str = "/lib/firmware/rtlbt/rtl8822cs_config";
    let uart = ["/dev/ttyS1", "/dev/ttyAML1"].into_iter().find(|p| Path::new(p).exists()).unwrap_or("/dev/ttyS1");

    let reset_rfkill = || {
        if let Ok(entries) = fs::read_dir("/sys/class/rfkill") {
            for e in entries.flatten() {
                if fs::read_to_string(e.path().join("type")).map(|s| s.trim() == "bluetooth").unwrap_or(false) {
                    let st = e.path().join("state");
                    let _ = fs::write(&st, "0\n");
                    thread::sleep(Duration::from_millis(150));
                    let _ = fs::write(&st, "1\n");
                    thread::sleep(Duration::from_millis(500));
                }
            }
        }
    };

    let act = args.first().map(String::as_str).unwrap_or("init");
    if act == "scan" {
        if Command::new("hcitool").args(["-i", "hci0", "scan"]).status().map(|s| s.success()).unwrap_or(false) {
            return 0;
        }
    }
    reset_rfkill();
    let Ok(f) = OpenOptions::new().read(true).write(true).custom_flags(0o4400).open(uart) else {
        eprintln!("[BT] Error: {uart} not found");
        return 1;
    };
    let fd = f.as_raw_fd();
    for rtscts in [true, false] {
        config_uart(fd, B115200, false, rtscts);
        let pkt = [0x01u8, 0x01, 0x10, 0x00];
        write_fd(fd, &pkt);
        let mut pfd = PollFd { fd, events: POLLIN, revents: 0 };
        if unsafe { poll(&mut pfd, 1, 350) } > 0 {
            let mut resp = [0u8; 64];
            let n = recv_or_read(fd, &mut resp);
            if n > 0 && resp[0] == 0x04 {
                println!("[BT] Controller responded on {uart} (H4)");
                let _ = fs::write(STATE, "h4 Unknown\n");
                return 0;
            }
        }
    }
    let _ = (FW, CFG);
    println!("[BT] Checked UART controller on {uart}");
    0
}

