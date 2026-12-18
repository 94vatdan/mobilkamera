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
use std::time::{Duration, Instant};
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
        frames.reset();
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

    let mut decoder = open_decoder(width, height, true)?;
    let mut pending_config: Vec<u8> = Vec::new();
    let mut frames_seen = 0u64;
    let mut stats = Stats { all_black: true, ..Default::default() };
    let mut errors_in_row = 0u32;
    let mut hw_verified = false;
    let clock = Instant::now();
    let mut last_ping = Instant::now() - Duration::from_secs(10);
    let mut last_report = Instant::now();

    while running.load(Ordering::SeqCst) {
        // Mål tur-retur-tiden til mobilen én gang i sekundet.
        if last_ping.elapsed() >= Duration::from_secs(1) {
            let mut p = PING_TAG.to_vec();
            p.extend_from_slice(&(clock.elapsed().as_micros() as u64).to_be_bytes());
            shared::write_message(&mut s, msg::PING, &p).map_err(|e| e.to_string())?;
            last_ping = Instant::now();
        }

        let m = shared::read_message(&mut s).map_err(|e| e.to_string())?;
        let arrived = Instant::now();
        match m.kind {
            msg::VIDEO if m.flags & msg::FLAG_CONFIG != 0 => {
                // SPS/PPS: legges foran neste bilde.
                pending_config = m.payload;
            }
            msg::VIDEO => {
                if m.reserved != 0xFFFF && m.reserved != 0 {
                    stats.phone_ms_sum += m.reserved as u64;
                    stats.phone_n += 1;
                }
                let data = if pending_config.is_empty() {
                    m.payload
                } else {
                    let mut d = std::mem::take(&mut pending_config);
                    d.extend_from_slice(&m.payload);
                    d
                };
                let st = &mut stats;
                let result = decoder.decode(&data, m.pts_us, |y, uv, stride, w, h| {
                    // Én kopi: rett fra dekoderen inn i bufferen Windows får.
                    let Ok(buf) = FrameStore::new_buffer(width, height) else { return };
                    let size = (width * height * 3 / 2) as usize;
                    let mut ptr = std::ptr::null_mut();
                    if unsafe { buf.Lock(&mut ptr, None, None) }.is_err() {
                        return;
                    }
                    let out = unsafe { std::slice::from_raw_parts_mut(ptr, size) };
                    copy_nv12(y, uv, stride, w, h, out, width, height);
                    let _ = unsafe { buf.Unlock() };
                    frames.publish(buf);
                    st.decoded += 1;
                    st.decode_us_sum += arrived.elapsed().as_micros() as u64;
                    let (avg, max) = luma_stats(y, stride, w, h);
                    st.luma_sum += avg;
                    st.all_black = st.all_black && max <= 16;
                    st.checked += 1;
                });
                // Skjermkort-dekoderen leverer bilder, men alle er helt svarte: bytt til prosessoren.
                if decoder.is_hardware() && !hw_verified {
                    if !stats.all_black {
                        hw_verified = true;
                    } else if stats.checked >= 90 {
                        log("Skjermkortet gir bare svarte bilder. Bytter til prosessoren.");
                        decoder = open_decoder(width, height, false)?;
                        shared::write_message(&mut s, msg::KEYFRAME, &[]).map_err(|e| e.to_string())?;
                    }
                }
                match result {
                    Ok(()) => errors_in_row = 0,
                    Err(e) => {
                        stats.errors += 1;
                        errors_in_row += 1;
                        log(&format!("Dekodingsfeil: {e}. Ber om nytt nøkkelbilde."));
                        if decoder.is_hardware() && errors_in_row >= 10 {
                            log("Skjermkortet klarer ikke å dekode denne strømmen. Bytter til prosessoren.");
                            decoder = open_decoder(width, height, false)?;
                            errors_in_row = 0;
                        }
                        shared::write_message(&mut s, msg::KEYFRAME, &[]).map_err(|e| e.to_string())?;
                    }
                }
                frames_seen += 1;
                if frames_seen == 1 {
                    let (w, h) = decoder.size();
                    log(&format!("Første bilde mottatt ({w}×{h})"));
                }
            }
            msg::PING if m.payload.len() == PING_TAG.len() + 8 && m.payload.starts_with(PING_TAG) => {
                // Svar på vår egen PING: tur-retur-tid.
                let sent = u64::from_be_bytes(m.payload[PING_TAG.len()..].try_into().unwrap());
                let rtt = (clock.elapsed().as_micros() as u64).saturating_sub(sent);
                stats.rtt_us_sum += rtt;
                stats.rtt_n += 1;
            }
            msg::PING => {
                shared::write_message(&mut s, msg::PING, &m.payload).map_err(|e| e.to_string())?;
            }
            _ => {}
        }

        if last_report.elapsed() >= Duration::from_secs(5) {
            log(&stats.report(frames.take_delivery_ms(), decoder.is_hardware()));
            stats = Stats { all_black: stats.all_black && !hw_verified, checked: stats.checked, ..Default::default() };
            last_report = Instant::now();
        }
    }
    Ok(())
}

const PING_TAG: &[u8] = b"MKP1";

fn open_decoder(width: u32, height: u32, try_hardware: bool) -> Result<Decoder, String> {
    if try_hardware {
        match Decoder::new(width, height, shared::FPS, true) {
            Ok(d) => {
                log("Dekoder på skjermkortet (maskinvare).");
                return Ok(d);
            }
            Err(e) => log(&format!("Skjermkort-dekoding er ikke tilgjengelig ({e}). Bruker prosessoren.")),
        }
    }
    let d = Decoder::new(width, height, shared::FPS, false).map_err(|e| format!("dekoder: {e}"))?;
    log("Dekoder på prosessoren (programvare).");
    Ok(d)
}

/// Tall for de siste 5 sekundene, til loggen.
#[derive(Default)]
struct Stats {
    decoded: u64,
    errors: u64,
    luma_sum: u64,
    /// Fra bildet kom inn til det var dekodet og klart.
    decode_us_sum: u64,
    /// Bildets alder da mobilen sendte det (kamera + koding + kø på mobilen).
    phone_ms_sum: u64,
    phone_n: u64,
    rtt_us_sum: u64,
    rtt_n: u64,
    /// Har alle bildene så langt vært helt svarte (nøyaktig 16)?
    all_black: bool,
    checked: u64,
}

impl Stats {
    fn report(&self, delivery_ms: Option<f64>, hardware: bool) -> String {
        let avg = |sum: f64, n: u64| (n > 0).then(|| sum / n as f64);
        let phone = avg(self.phone_ms_sum as f64, self.phone_n);
        let net = avg(self.rtt_us_sum as f64 / 2000.0, self.rtt_n);
        let decode = avg(self.decode_us_sum as f64 / 1000.0, self.decoded);
        let fmt = |v: Option<f64>| v.map(|x| format!("{x:.0}")).unwrap_or_else(|| "?".into());
        let total = match (phone, net, decode, delivery_ms) {
            (Some(a), Some(b), Some(c), Some(d)) => format!("{:.0} ms", a + b + c + d),
            _ => "?".into(),
        };
        format!(
            "Siste 5 s: {} bilder ({:.0}/s), {} feil, lysstyrke {} | forsinkelse ca {total} = mobil {} + nett {} + dekoding {} ({}) + levering {} ms",
            self.decoded,
            self.decoded as f64 / 5.0,
            self.errors,
            self.luma_sum / self.decoded.max(1),
            fmt(phone),
            fmt(net),
            fmt(decode),
            if hardware { "skjermkort" } else { "prosessor" },
            fmt(delivery_ms),
        )
    }
}

/// Gjennomsnittlig og høyeste lysstyrke i et rutenett av punkter (billig). 16 = svart, 235 = hvit.
fn luma_stats(y: &[u8], stride: usize, w: u32, h: u32) -> (u64, u8) {
    let (mut sum, mut n, mut max) = (0u64, 0u64, 0u8);
    for r in (0..h as usize).step_by(64) {
        for c in (0..w as usize).step_by(64) {
            let v = y[r * stride + c];
            sum += v as u64;
            max = max.max(v);
            n += 1;
        }
    }
    (sum / n.max(1), max)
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
