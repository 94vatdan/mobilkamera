//! Felles kode for tray-appen og kamera-DLL-en: protokoll, stier og logging.
//! Bare std, så den er liten og kan brukes i begge.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

/// CLSID for kamera-DLL-en (media source). Må stemme med install.ps1.
pub const VCAM_CLSID: u128 = 0x7e3b2a4c_5d61_4f8a_9c2e_1b4d6f8a0c31;
pub const VCAM_CLSID_STR: &str = "{7E3B2A4C-5D61-4F8A-9C2E-1B4D6F8A0C31}";
pub const CAMERA_NAME: &str = "Mobilkamera";

pub const CONTROL_PORT: u16 = 27183;
pub const SERVICE_TYPE: &str = "_mobilkamera._tcp.local.";

/// Fast format i fase 1.
pub const WIDTH: u32 = 1920;
pub const HEIGHT: u32 = 1080;
pub const FPS: u32 = 30;
pub const BITRATE: u32 = 8_000_000;

// ---------- Stier ----------

/// `C:\ProgramData\Mobilkamera`. Både tray-appen (din bruker) og kamera-DLL-en
/// (Windows Frame Server, LOCAL SERVICE) kan lese herfra.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("Mobilkamera")
}

/// Mappen programfilene ligger i, og som auto-oppdateringen skriver til.
pub fn app_dir() -> PathBuf {
    data_dir().join("app")
}

/// Tray-appen skriver mobilens adresse hit (`ip:port`). DLL-en leser den.
pub fn phone_file() -> PathBuf {
    data_dir().join("phone.txt")
}

/// Finnes mens en app (Discord osv.) bruker kameraet. Oppdateringen venter da.
pub fn in_use_file() -> PathBuf {
    data_dir().join("in_use")
}

pub fn read_phone_addr() -> Option<SocketAddr> {
    fs::read_to_string(phone_file()).ok()?.trim().parse().ok()
}

pub fn write_phone_addr(addr: SocketAddr) -> io::Result<()> {
    let tmp = data_dir().join("phone.txt.tmp");
    fs::write(&tmp, addr.to_string())?;
    fs::rename(tmp, phone_file())
}

// ---------- Logging ----------

/// Enkel logg til `C:\ProgramData\Mobilkamera\<navn>.log`, maks ca. 1 MB.
pub fn log(name: &str, msg: &str) {
    let path = data_dir().join(format!("{name}.log"));
    if fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = fs::rename(&path, data_dir().join(format!("{name}.old.log")));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}

// ---------- Protokoll (se docs/protokoll.md) ----------

pub mod msg {
    pub const HELLO: u8 = 0x01;
    pub const START: u8 = 0x02;
    pub const STOP: u8 = 0x03;
    pub const VIDEO: u8 = 0x04;
    pub const KEYFRAME: u8 = 0x06;
    pub const PING: u8 = 0x07;

    pub const FLAG_KEY: u8 = 0x01;
    pub const FLAG_CONFIG: u8 = 0x02;
}

pub const HEADER_SIZE: usize = 16;
/// Et 1080p-nøkkelbilde ved høy bitrate er godt under dette.
pub const MAX_PAYLOAD: usize = 8 * 1024 * 1024;

pub struct Message {
    pub kind: u8,
    pub flags: u8,
    /// Header-feltet «reservert». For VIDEO fra nyere mobilapper: bildets alder i ms
    /// da mobilen sendte det (0xFFFF = ukjent). Eldre mobilapper sender 0.
    pub reserved: u16,
    pub pts_us: i64,
    pub payload: Vec<u8>,
}

pub fn read_message(r: &mut impl Read) -> io::Result<Message> {
    let mut h = [0u8; HEADER_SIZE];
    r.read_exact(&mut h)?;
    let len = u32::from_be_bytes([h[4], h[5], h[6], h[7]]) as usize;
    if len > MAX_PAYLOAD {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "for stor melding"));
    }
    let pts_us = i64::from_be_bytes(h[8..16].try_into().unwrap());
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    let reserved = u16::from_be_bytes([h[2], h[3]]);
    Ok(Message { kind: h[0], flags: h[1], reserved, pts_us, payload })
}

pub fn write_message(w: &mut impl Write, kind: u8, payload: &[u8]) -> io::Result<()> {
    let mut buf = Vec::with_capacity(HEADER_SIZE + payload.len());
    buf.push(kind);
    buf.push(0);
    buf.extend_from_slice(&[0, 0]);
    buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    buf.extend_from_slice(&0i64.to_be_bytes());
    buf.extend_from_slice(payload);
    w.write_all(&buf)?;
    w.flush()
}

/// START-meldingens innhold: bredde, høyde, fps, bitrate (4 × u32, big endian).
pub fn start_payload(width: u32, height: u32, fps: u32, bitrate: u32) -> Vec<u8> {
    [width, height, fps, bitrate].iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// Kobler til mobilen og venter på HELLO. Returnerer forbindelsen og HELLO-teksten (JSON).
pub fn connect_phone(addr: SocketAddr) -> io::Result<(TcpStream, String)> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let hello = read_message(&mut s)?;
    if hello.kind != msg::HELLO {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "mobilen svarte ikke med HELLO"));
    }
    Ok((s, String::from_utf8_lossy(&hello.payload).into_owned()))
}

// ---------- Versjon ----------

/// Sammenligner "0.10.2" > "0.9.9" riktig.
pub fn version_newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> { v.split(['.', '-']).map(|p| p.parse().unwrap_or(0)).collect() };
    parse(candidate) > parse(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut buf = Vec::new();
        write_message(&mut buf, msg::START, &start_payload(1920, 1080, 30, 8_000_000)).unwrap();
        let m = read_message(&mut buf.as_slice()).unwrap();
        assert_eq!(m.kind, msg::START);
        assert_eq!(m.payload.len(), 16);
        assert_eq!(u32::from_be_bytes(m.payload[0..4].try_into().unwrap()), 1920);
    }

    #[test]
    fn versions() {
        assert!(version_newer("0.10.0", "0.9.9"));
        assert!(!version_newer("0.2.0", "0.2.0"));
        assert!(version_newer("1.0.0", "0.99.0"));
    }
}
