use std::ffi::CString;
use std::fs;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::os::raw::c_void;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::sys::{
    atomic_write_bytes, close, format_local, format_utc, if_nametoindex, now_unix_i64, recv, send,
    setsockopt, socket, SockAddrNl, Timespec, AF_NETLINK, CLOCK_REALTIME, NETLINK_ADD_MEMBERSHIP,
    NETLINK_GENERIC, SOL_NETLINK,
};

// =====================================================================
// 1. NTP (SNTP UDP/123 + RTC + timezone)
// =====================================================================
const NTP_DELTA: u64 = 2_208_988_800;
const LAST_TIME_FILE: &str = "/var/lib/atrios/last_time";
const NTP_SERVERS: &[&str] = &[
    // Direct IPv4 NTP fallbacks first/mixed so boot sync succeeds even before DNS/resolv.conf settles
    "162.159.200.1",
    "ru.pool.ntp.org",
    "216.239.35.0",
    "162.159.200.123",
    "pool.ntp.org",
    "time.cloudflare.com",
    "time.google.com",
    "194.190.168.1",
    "ntp1.stratum2.ru",
];

fn sntp_query(host: &str) -> Result<f64, String> {
    let mut pkt = [0u8; 48];
    pkt[0] = 0x1b;
    let addrs: Vec<SocketAddr> = format!("{host}:123")
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .filter(|a| a.is_ipv4())
        .collect();
    let addr = *addrs.first().ok_or("No IPv4 address for NTP host")?;
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    let _ = sock.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = sock.set_write_timeout(Some(Duration::from_secs(2)));
    let t0 = Instant::now();
    sock.send_to(&pkt, addr).map_err(|e| e.to_string())?;
    let mut resp = [0u8; 1024];
    let (n, _) = sock.recv_from(&mut resp).map_err(|e| e.to_string())?;
    let rtt = t0.elapsed().as_secs_f64();
    if n < 48 {
        return Err("short NTP response".into());
    }
    let stratum = resp[1];
    if stratum == 0 || stratum > 15 {
        return Err(format!("invalid NTP stratum {stratum}"));
    }
    let sec = u32::from_be_bytes(resp[40..44].try_into().unwrap()) as u64;
    let frac = u32::from_be_bytes(resp[44..48].try_into().unwrap()) as f64;
    if sec <= NTP_DELTA + 1_700_000_000 {
        return Err("invalid NTP timestamp".into());
    }
    Ok(((sec - NTP_DELTA) as f64) + (frac / 4_294_967_296.0) + rtt / 2.0)
}

fn set_system_time(unix_ts: f64) {
    let secs = unix_ts.floor() as i64;
    let nsec = ((unix_ts - (secs as f64)) * 1e9) as i64;
    let ts = Timespec { tv_sec: secs, tv_nsec: nsec.clamp(0, 999_999_999) };
    let rc = unsafe { crate::sys::clock_settime(CLOCK_REALTIME, &ts) };
    if rc != 0 {
        let t_str = format_utc("%Y-%m-%d %H:%M:%S", secs);
        let _ = Command::new("date").args(["-u", "-s", &t_str]).status();
    }
    let _ = atomic_write_bytes(Path::new(LAST_TIME_FILE), format!("{secs}\n").as_bytes(), 0o644, true);
    for hw in ["/sbin/hwclock", "/usr/sbin/hwclock"] {
        if Path::new(hw).exists() {
            let _ = Command::new(hw)
                .args(["-w", "-u"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            break;
        }
    }
}

fn ntp_sync_once(quiet: bool) -> bool {
    let mut last_err = String::from("no NTP servers");
    for srv in NTP_SERVERS {
        match sntp_query(srv) {
            Ok(ts) => {
                set_system_time(ts);
                if !quiet {
                    println!(
                        "[atrios-ntp] Synced via {srv}: {}",
                        format_local("%Y-%m-%d %H:%M:%S %Z", None)
                    );
                }
                return true;
            }
            Err(e) => last_err = e,
        }
    }
    if !quiet {
        eprintln!("[atrios-ntp] Sync failed: {last_err}");
    }
    false
}

pub fn run_ntp(args: &[String]) -> i32 {
    let cmd = args.first().map(String::as_str).unwrap_or("status");
    match cmd {
        "sync" | "now" => {
            if ntp_sync_once(false) { 0 } else { 1 }
        }
        "daemon" => {
            if now_unix_i64() < 1_700_000_000 {
                for hw in ["/sbin/hwclock", "/usr/sbin/hwclock"] {
                    if Path::new(hw).exists() {
                        let _ = Command::new(hw)
                            .args(["-s", "-u"])
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                        break;
                    }
                }
            }
            if now_unix_i64() < 1_700_000_000 {
                if let Ok(saved) = fs::read_to_string(LAST_TIME_FILE) {
                    if let Ok(ts) = saved.trim().parse::<i64>() {
                        if ts >= 1_700_000_000 {
                            set_system_time(ts as f64);
                            println!("[atrios-ntp] Restored fallback clock from {LAST_TIME_FILE}");
                        }
                    }
                }
            }
            loop {
                if ntp_sync_once(false) {
                    thread::sleep(Duration::from_secs(15 * 60));
                } else {
                    thread::sleep(Duration::from_secs(3));
                }
            }
        }
        "tz" | "timezone" if args.len() > 1 => {
            let tz_name = &args[1];
            let zone_dir = Path::new("/usr/share/zoneinfo");
            let Ok(base) = fs::canonicalize(zone_dir) else {
                eprintln!("Zoneinfo missing");
                return 1;
            };
            let Ok(target) = fs::canonicalize(zone_dir.join(tz_name)) else {
                eprintln!("Error: timezone '{tz_name}' not found in /usr/share/zoneinfo");
                return 1;
            };
            if !target.starts_with(&base) || !target.is_file() {
                eprintln!("Error: invalid timezone '{tz_name}'");
                return 1;
            }
            let _ = fs::remove_file("/etc/localtime");
            if let Err(e) = std::os::unix::fs::symlink(&target, "/etc/localtime") {
                eprintln!("Error setting timezone: {e}");
                return 1;
            }
            let _ = fs::write("/etc/timezone", format!("{tz_name}\n"));
            println!(
                "[atrios-ntp] Timezone set to {tz_name} ({})",
                format_local("%Y-%m-%d %H:%M:%S %Z", None)
            );
            0
        }
        "status" => {
            let mut tz = "UTC".to_string();
            if let Ok(s) = fs::read_to_string("/etc/timezone") {
                if !s.trim().is_empty() {
                    tz = s.trim().into();
                }
            } else if let Ok(p) = fs::read_link("/etc/localtime") {
                let s = p.to_string_lossy().into_owned();
                tz = s.replace("/usr/share/zoneinfo/", "");
            }
            let now = now_unix_i64();
            println!("Local time : {}", format_local("%Y-%m-%d %H:%M:%S %Z (%z)", Some(now)));
            println!("UTC time   : {} UTC", format_utc("%Y-%m-%d %H:%M:%S", now));
            println!("Timezone   : {tz}");
            0
        }
        _ => {
            println!("Usage: atrios time [status|sync|tz <Region/City>|daemon]");
            1
        }
    }
}

// =====================================================================
// 2. MICPROBE
// =====================================================================
pub fn run_micprobe(_args: &[String]) -> i32 {
    const CARD: &str = "AMLAUGESOUND";
    const TMP: &str = "/tmp/atrios-micprobe.wav";
    let amixer = |args: &[&str]| {
        let _ = Command::new("amixer")
            .arg("-c")
            .arg(CARD)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    };
    println!("AtriOS microphone path probe");
    println!("{}", "=".repeat(60));
    amixer(&["cset", "name=Audio Out Sink", "1"]);
    for i in 1..=4 {
        amixer(&["cset", &format!("name=Loopback ADC{i}_MUTE"), "0"]);
    }
    for (n, v) in [
        ("Loopback ADC1_MAX_GAIN", "188"),
        ("Loopback ADC2_MAX_GAIN", "203"),
        ("Loopback ADC3_MAX_GAIN", "191"),
        ("Loopback ADC4_MAX_GAIN", "191"),
    ] {
        amixer(&["cset", &format!("name={n}"), v]);
    }
    let sources = [
        ("LOOPBACK_A", "7"),
        ("LOOPBACK_B", "9"),
        ("TDMIN_LB", "6"),
        ("TDMIN_B", "1"),
        ("PDMIN", "4"),
    ];
    let mut found = Vec::new();
    for (name, idx) in sources {
        amixer(&["cset", "name=Audio In Source", name]);
        amixer(&["cset", "name=Audio In Source", idx]);
        for dev in [0, 3, 1] {
            let _ = fs::remove_file(TMP);
            let mut recorded = false;
            for c in [CARD, "0"] {
                if Command::new("arecord")
                    .args([
                        "-q",
                        "-D",
                        &format!("hw:{c},{dev}"),
                        "-c",
                        "2",
                        "-r",
                        "48000",
                        "-f",
                        "S32_LE",
                        "-d",
                        "1",
                        TMP,
                    ])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
                    && fs::metadata(TMP).map(|m| m.len() > 44).unwrap_or(false)
                {
                    recorded = true;
                    break;
                }
            }
            if !recorded {
                println!("source={name:10} dev={dev}  capture failed");
                continue;
            }
            let Ok(data) = fs::read(TMP) else { continue };
            if data.len() < 48 { continue; }
            let ch = u16::from_le_bytes([data[22], data[23]]) as usize;
            let bits = u16::from_le_bytes([data[34], data[35]]);
            if bits != 32 || ch == 0 {
                println!("source={name:10} dev={dev}  unsupported format");
                continue;
            }
            let mut pos = 12usize;
            let mut payload = &data[44..];
            while pos + 8 <= data.len() {
                let sz = u32::from_le_bytes(data[pos + 4..pos + 8].try_into().unwrap()) as usize;
                if &data[pos..pos + 4] == b"data" && pos + 8 + sz <= data.len() {
                    payload = &data[pos + 8..pos + 8 + sz];
                    break;
                }
                pos += 8 + sz + (sz & 1);
            }
            let n_samples = payload.len() / 4;
            let mut left = Vec::with_capacity(n_samples / ch + 1);
            for i in (0..n_samples).step_by(ch) {
                left.push(i32::from_le_bytes(payload[i * 4..i * 4 + 4].try_into().unwrap()));
            }
            if left.is_empty() { continue; }
            let peak = left.iter().map(|&x| (x as i64).abs()).max().unwrap_or(0) as f64 / 2147483648.0;
            let rms = (left.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / left.len() as f64).sqrt() / 2147483648.0;
            let zc = left.windows(2).filter(|w| (w[0] >= 0) != (w[1] >= 0)).count();
            let zcr = (zc as f64) / ((left.len().saturating_sub(1)).max(1) as f64);
            println!("source={name:10} dev={dev}  rms={rms:.5} peak={peak:.5} zcr={zcr:.4}");
            if rms > 0.001 && peak > 0.01 {
                found.push((name, dev, rms, peak, zcr));
            }
        }
    }
    println!("{}", "=".repeat(60));
    if found.is_empty() {
        println!("No combination produced a signal above the noise floor.");
    } else {
        println!("Candidates with real signal:");
        for (name, dev, rms, peak, zcr) in found {
            println!("  source={name} dev={dev} rms={rms:.5} peak={peak:.5} zcr={zcr:.4}");
        }
    }
    0
}


// =====================================================================
// 7. WIFI-SCAN (nl80211 netlink / iw)
// =====================================================================
pub fn run_wifi_scan(_args: &[String]) -> i32 {
    if Command::new("iw")
        .args(["dev", "wlan0", "scan"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
    {
        return 0;
    }
    let Ok(c_if) = CString::new("wlan0") else { return 1 };
    let ifidx = unsafe { if_nametoindex(c_if.as_ptr()) };
    if ifidx == 0 {
        eprintln!("wlan0 not found");
        return 1;
    }
    let sock = unsafe { socket(AF_NETLINK, 3, NETLINK_GENERIC) };
    if sock < 0 {
        return 1;
    }
    let addr = SockAddrNl { nl_family: AF_NETLINK as u16, nl_pad: 0, nl_pid: 0, nl_groups: 0 };
    unsafe {
        if crate::sys::bind(sock, &addr as *const SockAddrNl as *const c_void, std::mem::size_of::<SockAddrNl>() as u32) != 0 {
            close(sock);
            return 1;
        }
    }
    let nla = |ty: u16, data: &[u8]| -> Vec<u8> {
        let len = (4 + data.len()) as u16;
        let pad = (4 - (len % 4)) % 4;
        let mut out = Vec::with_capacity(len as usize + pad as usize);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&ty.to_le_bytes());
        out.extend_from_slice(data);
        out.extend(std::iter::repeat(0u8).take(pad as usize));
        out
    };
    let mut req = vec![3u8, 1, 0, 0];
    req.extend_from_slice(&nla(2, b"nl80211\0"));
    let mut pkt = Vec::with_capacity(16 + req.len());
    pkt.extend_from_slice(&((16 + req.len()) as u32).to_le_bytes());
    pkt.extend_from_slice(&0x10u16.to_le_bytes());
    pkt.extend_from_slice(&1u16.to_le_bytes());
    pkt.extend_from_slice(&1u32.to_le_bytes());
    pkt.extend_from_slice(&0u32.to_le_bytes());
    pkt.extend_from_slice(&req);
    unsafe {
        send(sock, pkt.as_ptr() as *const c_void, pkt.len(), 0);
        let mut resp = [0u8; 4096];
        let _ = recv(sock, resp.as_mut_ptr() as *mut c_void, resp.len(), 0);
        let _ = setsockopt(sock, SOL_NETLINK, NETLINK_ADD_MEMBERSHIP, &0u32 as *const u32 as *const c_void, 4);
        close(sock);
    }
    let _ = ifidx;
    0
}

pub use crate::bt_tools::{run_bt_agent, run_bt_volume_sync, run_rtk_bt_bridge, run_rtk_bt_init};
