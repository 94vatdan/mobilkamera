//! Kabel: mobilen koblet til med USB.
//!
//! Bruker Googles `adb` (ligger ved siden av mobilkamera.exe). Når en mobil med
//! USB-feilsøking er koblet til, videresendes PC-ens 127.0.0.1:27183 til mobilens
//! port 27183 gjennom kabelen, og Mobilkamera-appen startes på mobilen.
//! Kamera-DLL-en kobler seg da til 127.0.0.1 i stedet for over Wi-Fi.
//! Trekkes kabelen ut, går vi tilbake til Wi-Fi.

use crate::discovery::{self, Phone};
use mobilkamera_shared as shared;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const APP_ACTIVITY: &str = "no.mobilkamera/.MainActivity";

/// Tekst til tray-menyen (tom = ingenting å vise).
pub static STATUS: Mutex<String> = Mutex::new(String::new());

fn adb_path() -> Option<PathBuf> {
    let p = std::env::current_exe().ok()?.parent()?.join("adb.exe");
    p.is_file().then_some(p)
}

/// Kjører adb uten å vise et konsollvindu. Returnerer stdout ved suksess.
fn adb(exe: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new(exe).args(args).creation_flags(CREATE_NO_WINDOW).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// (serienummer, tilstand) for hver tilkoblet enhet. Tilstand: device, unauthorized, offline …
fn devices(exe: &Path) -> Vec<(String, String)> {
    let Some(text) = adb(exe, &["devices"]) else { return Vec::new() };
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let mut parts = l.split_whitespace();
            Some((parts.next()?.to_string(), parts.next()?.to_string()))
        })
        .collect()
}

fn set_status(s: &str, on_change: &impl Fn()) {
    let mut g = STATUS.lock().unwrap();
    if *g != s {
        *g = s.to_string();
        drop(g);
        on_change();
    }
}

/// Kjører for alltid i en egen tråd.
pub fn run(on_change: impl Fn()) {
    let Some(exe) = adb_path() else {
        shared::log("app", "adb.exe mangler, så kabel er ikke tilgjengelig.");
        return;
    };
    let local = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, shared::CONTROL_PORT));
    let port = format!("tcp:{}", shared::CONTROL_PORT);
    let mut active: Option<String> = None;
    let mut last_forward = Instant::now();

    loop {
        let list = devices(&exe);
        let ready = list.iter().find(|(_, state)| state == "device").map(|(s, _)| s.clone());
        let unauthorized = list.iter().any(|(_, state)| state == "unauthorized");

        match (&ready, &active) {
            (Some(serial), a) if a.as_ref() != Some(serial) => {
                if adb(&exe, &["-s", serial, "forward", &port, &port]).is_some() {
                    let model = adb(&exe, &["-s", serial, "shell", "getprop", "ro.product.model"])
                        .map(|m| m.trim().to_string())
                        .filter(|m| !m.is_empty())
                        .unwrap_or_else(|| "Mobil".into());
                    // Åpne appen på mobilen, så det holder å plugge inn kabelen.
                    let _ = adb(&exe, &["-s", serial, "shell", "am", "start", "-n", APP_ACTIVITY]);
                    shared::log("app", &format!("Mobil koblet til med kabel: {model}"));
                    discovery::set_usb(Some(Phone { name: format!("{model} (kabel)"), addr: local }), &on_change);
                    set_status("Kabel: tilkoblet", &on_change);
                    active = Some(serial.clone());
                    last_forward = Instant::now();
                }
            }
            (None, Some(_)) => {
                shared::log("app", "Kabelen er trukket ut. Bruker Wi-Fi.");
                discovery::set_usb(None, &on_change);
                active = None;
            }
            (Some(serial), Some(_)) if last_forward.elapsed() > Duration::from_secs(15) => {
                // Videresendingen forsvinner hvis adb-serveren startes på nytt. Billig å fornye.
                let _ = adb(&exe, &["-s", serial, "forward", &port, &port]);
                last_forward = Instant::now();
            }
            _ => {}
        }

        if active.is_none() {
            if unauthorized {
                set_status("Kabel: trykk «Tillat» for USB-feilsøking på mobilen", &on_change);
            } else {
                set_status("", &on_change);
            }
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// Stopper adb-serveren når appen avsluttes, så den ikke ligger igjen.
pub fn shutdown() {
    if let Some(exe) = adb_path() {
        let _ = Command::new(exe).arg("kill-server").creation_flags(CREATE_NO_WINDOW).output();
    }
}
