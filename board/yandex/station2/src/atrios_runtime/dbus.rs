use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use crate::sys::geteuid;

// =====================================================================
// 3. Minimal D-Bus UNIX wire codec (used by bt-agent & bt-volume-sync & bt-control)
// =====================================================================
fn dbus_pad(buf: &mut Vec<u8>, align: usize) {
    while buf.len() % align != 0 {
        buf.push(0);
    }
}

pub(crate) fn dbus_enc_str(buf: &mut Vec<u8>, s: &str) {
    dbus_pad(buf, 4);
    buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
}

fn dbus_make_header(
    msg_type: u8,
    serial: u32,
    fields: &[(u8, &str, Vec<u8>)],
    body_len: usize,
) -> Vec<u8> {
    let mut fb = Vec::new();
    for (code, sig, val) in fields {
        dbus_pad(&mut fb, 8);
        fb.push(*code);
        fb.push(sig.len() as u8);
        fb.extend_from_slice(sig.as_bytes());
        fb.push(0);
        if matches!(*sig, "s" | "o" | "u") {
            dbus_pad(&mut fb, 4);
        }
        fb.extend_from_slice(val);
    }
    let mut hdr = Vec::with_capacity(16 + fb.len() + 8);
    hdr.push(b'l');
    hdr.push(msg_type);
    hdr.push(0);
    hdr.push(1);
    hdr.extend_from_slice(&(body_len as u32).to_le_bytes());
    hdr.extend_from_slice(&serial.to_le_bytes());
    hdr.extend_from_slice(&(fb.len() as u32).to_le_bytes());
    hdr.extend_from_slice(&fb);
    dbus_pad(&mut hdr, 8);
    hdr
}

#[allow(dead_code)]
pub(crate) struct DbusMsg {
    pub(crate) mtype: u8,
    pub(crate) serial: u32,
    interface: String,
    pub(crate) member: String,
    pub(crate) sender: String,
    pub(crate) body: Vec<u8>,
}

pub(crate) struct DbusConn {
    pub(crate) sock: UnixStream,
    serial: u32,
}

impl DbusConn {
    pub(crate) fn connect() -> Result<Self, String> {
        let mut sock = UnixStream::connect("/var/run/dbus/system_bus_socket").map_err(|e| e.to_string())?;
        let uid_str = unsafe { geteuid() }.to_string();
        let uid_hex = crate::sys::hex_lower(uid_str.as_bytes());
        sock.write_all(format!("\0AUTH EXTERNAL {uid_hex}\r\n").as_bytes())
            .map_err(|e| e.to_string())?;
        let mut line = [0u8; 256];
        let n = sock.read(&mut line).map_err(|e| e.to_string())?;
        if !line[..n].starts_with(b"OK") {
            return Err("DBus AUTH EXTERNAL failed".into());
        }
        sock.write_all(b"BEGIN\r\n").map_err(|e| e.to_string())?;
        let mut c = Self { sock, serial: 1 };
        let _ = c.call(
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "org.freedesktop.DBus",
            "Hello",
            None,
            &[],
        )?;
        Ok(c)
    }

    pub(crate) fn read_msg(&mut self) -> Result<DbusMsg, String> {
        let mut raw_hdr = [0u8; 16];
        self.sock.read_exact(&mut raw_hdr).map_err(|e| e.to_string())?;
        let mtype = raw_hdr[1];
        let body_len = u32::from_le_bytes(raw_hdr[4..8].try_into().unwrap()) as usize;
        let serial = u32::from_le_bytes(raw_hdr[8..12].try_into().unwrap());
        let fields_len = u32::from_le_bytes(raw_hdr[12..16].try_into().unwrap()) as usize;
        let padded_fields = (fields_len + 7) & !7;
        let mut fbuf = vec![0u8; padded_fields];
        self.sock.read_exact(&mut fbuf).map_err(|e| e.to_string())?;
        let mut body = vec![0u8; body_len];
        self.sock.read_exact(&mut body).map_err(|e| e.to_string())?;

        let mut interface = String::new();
        let mut member = String::new();
        let mut sender = String::new();
        let mut idx = 0usize;
        while idx < fields_len {
            idx = (idx + 7) & !7;
            if idx + 2 >= fields_len { break; }
            let code = fbuf[idx];
            let slen = fbuf[idx + 1] as usize;
            idx += 2;
            if idx + slen + 1 > fields_len { break; }
            let sig = &fbuf[idx..idx + slen];
            idx += slen + 1;
            if sig == b"s" || sig == b"o" {
                idx = (idx + 3) & !3;
                if idx + 4 > fields_len { break; }
                let vlen = u32::from_le_bytes(fbuf[idx..idx + 4].try_into().unwrap()) as usize;
                idx += 4;
                if idx + vlen + 1 > fbuf.len() { break; }
                let s = String::from_utf8_lossy(&fbuf[idx..idx + vlen]).into_owned();
                idx += vlen + 1;
                match code {
                    2 => interface = s,
                    3 => member = s,
                    7 => sender = s,
                    _ => {}
                }
            } else if sig == b"u" {
                idx = (idx + 3) & !3;
                idx += 4;
            } else if sig == b"g" {
                if idx >= fields_len { break; }
                let gl = fbuf[idx] as usize;
                idx += 1 + gl + 1;
            } else {
                break;
            }
        }
        Ok(DbusMsg { mtype, serial, interface, member, sender, body })
    }

    pub(crate) fn call(
        &mut self,
        path: &str,
        dest: &str,
        iface: &str,
        method: &str,
        sig: Option<&str>,
        body: &[u8],
    ) -> Result<DbusMsg, String> {
        let mut v_path = Vec::new();
        dbus_enc_str(&mut v_path, path);
        let mut v_dest = Vec::new();
        dbus_enc_str(&mut v_dest, dest);
        let mut v_if = Vec::new();
        dbus_enc_str(&mut v_if, iface);
        let mut v_meth = Vec::new();
        dbus_enc_str(&mut v_meth, method);
        let mut fields = vec![
            (1u8, "o", v_path),
            (6, "s", v_dest),
            (2, "s", v_if),
            (3, "s", v_meth),
        ];
        if let Some(sg) = sig {
            let mut v_sig = Vec::new();
            v_sig.push(sg.len() as u8);
            v_sig.extend_from_slice(sg.as_bytes());
            v_sig.push(0);
            fields.push((8, "g", v_sig));
        }
        let ser = self.serial;
        self.serial += 1;
        let hdr = dbus_make_header(1, ser, &fields, body.len());
        self.sock.write_all(&hdr).map_err(|e| e.to_string())?;
        if !body.is_empty() {
            self.sock.write_all(body).map_err(|e| e.to_string())?;
        }
        self.read_msg()
    }

    pub(crate) fn send_method_return(&mut self, dest: &str, reply_serial: u32) {
        let mut v_dest = Vec::new();
        dbus_enc_str(&mut v_dest, dest);
        let fields = vec![
            (6u8, "s", v_dest),
            (5u8, "u", reply_serial.to_le_bytes().to_vec()),
        ];
        let ser = self.serial;
        self.serial += 1;
        let hdr = dbus_make_header(2, ser, &fields, 0);
        let _ = self.sock.write_all(&hdr);
    }

    pub(crate) fn set_prop_bool(&mut self, path: &str, dest: &str, iface: &str, prop: &str, val: bool) {
        let mut body = Vec::new();
        dbus_enc_str(&mut body, iface);
        dbus_enc_str(&mut body, prop);
        body.extend_from_slice(b"\x01b\x00");
        dbus_pad(&mut body, 4);
        body.extend_from_slice(&(if val { 1u32 } else { 0 }).to_le_bytes());
        let _ = self.call(
            path,
            dest,
            "org.freedesktop.DBus.Properties",
            "Set",
            Some("ssv"),
            &body,
        );
    }

    pub(crate) fn set_prop_u16(&mut self, path: &str, dest: &str, iface: &str, prop: &str, val: u16) {
        let mut body = Vec::new();
        dbus_enc_str(&mut body, iface);
        dbus_enc_str(&mut body, prop);
        body.extend_from_slice(b"\x01q\x00");
        dbus_pad(&mut body, 2);
        body.extend_from_slice(&val.to_le_bytes());
        let _ = self.call(
            path,
            dest,
            "org.freedesktop.DBus.Properties",
            "Set",
            Some("ssv"),
            &body,
        );
    }
}

fn extract_ascii_paths(data: &[u8], prefix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let pb = prefix.as_bytes();
    let mut i = 0;
    while i + pb.len() < data.len() {
        if &data[i..i + pb.len()] == pb {
            let mut end = i + pb.len();
            while end < data.len()
                && (data[end].is_ascii_alphanumeric() || matches!(data[end], b'/' | b'_' | b'-' | b':'))
            {
                end += 1;
            }
            if let Ok(s) = std::str::from_utf8(&data[i..end]) {
                if !out.iter().any(|x| x == s) {
                    out.push(s.to_string());
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

pub fn dbus_bluez_transports() -> Vec<String> {
    let Ok(mut conn) = DbusConn::connect() else { return Vec::new() };
    let Ok(reply) = conn.call(
        "/",
        "org.bluez",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
        &[],
    ) else { return Vec::new() };
    extract_ascii_paths(&reply.body, "/org/bluez/hci0/dev_")
        .into_iter()
        .filter(|s| s.contains("/fd"))
        .collect()
}

pub fn dbus_bluealsa_pcms() -> Vec<String> {
    let Ok(mut conn) = DbusConn::connect() else { return Vec::new() };
    let Ok(reply) = conn.call(
        "/org/bluealsa",
        "org.bluealsa",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
        &[],
    ) else { return Vec::new() };
    if reply.mtype == 3 {
        return Vec::new();
    }
    extract_ascii_paths(&reply.body, "/org/bluealsa/")
}

