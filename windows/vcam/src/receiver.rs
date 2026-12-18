//! Mottakertråden: kobler til mobilen, sender START, dekoder video og legger
//! siste bilde i [`FrameStore`]. Stopper (og sender STOP) når kameraet lukkes.

use crate::decoder::Decoder;
use crate::frames::FrameStore;
use crate::log;
use mobilkamera_shared::{self as shared, msg};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Media::MediaFoundation::{MF_VERSION, MFSTARTUP_LITE, MFShutdown, MFStartup};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

pub struct Receiver {
    running: Arc<AtomicBool>,
    socket: Arc<Mutex<Option<TcpStream>>>,
    thread: Option<JoinHandle<()>>,
}

impl Receiver {
    pub fn start(frames: Arc<FrameStore>, width: u32, height: u32) -> Self {
        let running = Arc::new(AtomicBool::new(true));
        let socket = Arc::new(Mutex::new(None));
        let (r, s) = (running.clone(), socket.clone());
        let thread = std::thread::Builder::new()
            .name("mobilkamera-receiver".into())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
                }
                run(&r, &s, &frames, width, height);
                unsafe {
                    let _ = MFShutdown();
                    CoUninitialize();
                }
            })
            .ok();
        Self { running, socket, thread }
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(s) = self.socket.lock().unwrap().as_mut() {
            // Si fra til mobilen at kameraet kan slås av, og avbryt lesingen.
            let _ = shared::write_message(s, msg::STOP, &[]);
            let _ = s.shutdown(Shutdown::Both);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(running: &AtomicBool, socket: &Mutex<Option<TcpStream>>, frames: &FrameStore, width: u32, height: u32) {
    let mut last_error = String::new();
    while running.load(Ordering::SeqCst) {
        let Some(addr) = shared::read_phone_addr() else {
            note(&mut last_error, "Ingen mobil funnet ennå (tray-appen har ikke skrevet phone.txt)");
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        match stream_from(addr, running, socket, frames, width, height) {
            Ok(()) => {}
            Err(e) => note(&mut last_error, &format!("Forbindelse til {addr}: {e}")),
        }
        *socket.lock().unwrap() = None;
        frames.reset(width, height);
        if running.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(1)); // prøv igjen
        }
    }
}

/// Logger bare når feilen endrer seg, så loggen ikke fylles opp.
fn note(last: &mut String, msg: &str) {
    if last != msg {
        log(msg);
        *last = msg.to_string();
    }
}

fn stream_from(
    addr: std::net::SocketAddr,
    running: &AtomicBool,
    socket: &Mutex<Option<TcpStream>>,
    frames: &FrameStore,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let (mut s, hello) = shared::connect_phone(addr).map_err(|e| e.to_string())?;
    log(&format!("Koblet til {addr}: {hello}"));
    s.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
    *socket.lock().unwrap() = Some(s.try_clone().map_err(|e| e.to_string())?);
    if !running.load(Ordering::SeqCst) {
        return Ok(());
    }
    shared::write_message(&mut s, msg::START, &shared::start_payload(width, height, shared::FPS, shared::BITRATE))
        .map_err(|e| e.to_string())?;

    let mut decoder = Decoder::new(width, height, shared::FPS).map_err(|e| format!("dekoder: {e}"))?;
    let mut pending_config: Vec<u8> = Vec::new();
    let mut frames_seen = 0u64;
    let mut decoded = 0u64;
    let mut luma_sum = 0u64;
    let mut errors = 0u64;
    let mut last_report = std::time::Instant::now();

    while running.load(Ordering::SeqCst) {
        let m = shared::read_message(&mut s).map_err(|e| e.to_string())?;
        match m.kind {
            msg::VIDEO if m.flags & msg::FLAG_CONFIG != 0 => {
                // SPS/PPS: legges foran neste bilde.
                pending_config = m.payload;
            }
            msg::VIDEO => {
                let data = if pending_config.is_empty() {
                    m.payload
                } else {
                    let mut d = std::mem::take(&mut pending_config);
                    d.extend_from_slice(&m.payload);
                    d
                };
                let result = decoder.decode(&data, m.pts_us, |y, uv, stride, w, h| {
                    decoded += 1;
                    // Gjennomsnittlig lysstyrke i et rutenett av punkter (billig).
                    let (mut sum, mut n) = (0u64, 0u64);
                    for r in (0..h as usize).step_by(64) {
                        for c in (0..w as usize).step_by(64) {
                            sum += y[r * stride + c] as u64;
                            n += 1;
                        }
                    }
                    luma_sum += sum / n.max(1);
                    frames.publish(|out| copy_nv12(y, uv, stride, w, h, out, width, height));
                });
                if result.is_err() {
                    errors += 1;
                }
                if last_report.elapsed() >= Duration::from_secs(5) {
                    log(&format!(
                        "Siste 5 s: {frames_seen} mottatt totalt, {decoded} dekodet, {errors} feil, snitt-lysstyrke {} (16=svart, 235=hvit)",
                        luma_sum / decoded.max(1)
                    ));
                    decoded = 0;
                    luma_sum = 0;
                    errors = 0;
                    last_report = std::time::Instant::now();
                }
                if let Err(e) = result {
                    log(&format!("Dekodingsfeil: {e}. Ber om nytt nøkkelbilde."));
                    shared::write_message(&mut s, msg::KEYFRAME, &[]).map_err(|e| e.to_string())?;
                }
                frames_seen += 1;
                if frames_seen == 1 {
                    let (w, h) = decoder.size();
                    log(&format!("Første bilde mottatt ({w}×{h})"));
                }
            }
            msg::PING => {
                shared::write_message(&mut s, msg::PING, &m.payload).map_err(|e| e.to_string())?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Kopierer et dekodet NV12-bilde inn i det faste formatet kameraet tilbyr.
/// Er størrelsen lik (vanlig), er det en ren radkopi. Ellers skaleres det enkelt (nærmeste punkt).
#[allow(clippy::too_many_arguments)]
fn copy_nv12(y: &[u8], uv: &[u8], stride: usize, sw: u32, sh: u32, out: &mut [u8], dw: u32, dh: u32) {
    let (sw, sh, dw, dh) = (sw as usize, sh as usize, dw as usize, dh as usize);
    let (out_y, out_uv) = out.split_at_mut(dw * dh);
    if sw == dw && sh == dh {
        for row in 0..dh {
            out_y[row * dw..][..dw].copy_from_slice(&y[row * stride..][..dw]);
        }
        for row in 0..dh / 2 {
            out_uv[row * dw..][..dw].copy_from_slice(&uv[row * stride..][..dw]);
        }
        return;
    }
    for row in 0..dh {
        let sy = row * sh / dh;
        for col in 0..dw {
            out_y[row * dw + col] = y[sy * stride + col * sw / dw];
        }
    }
    for row in 0..dh / 2 {
        let sy = row * (sh / 2) / (dh / 2);
        for col in 0..dw / 2 {
            let sx = col * (sw / 2) / (dw / 2);
            out_uv[row * dw + col * 2] = uv[sy * stride + sx * 2];
            out_uv[row * dw + col * 2 + 1] = uv[sy * stride + sx * 2 + 1];
        }
    }
}
