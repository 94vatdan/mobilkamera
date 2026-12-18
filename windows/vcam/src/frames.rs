//! Siste dekodede bilde, delt mellom mottakertråden og kamerastrømmen.
//!
//! Mottakeren skriver hvert bilde én gang rett inn i en Media Foundation-buffer.
//! Kamerastrømmen gir den samme bufferen videre til Windows uten å kopiere den igjen.

use crate::FreeThreaded;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::{IMFMediaBuffer, MFCreateMemoryBuffer};
use windows::core::Result;

pub struct FrameStore {
    inner: Mutex<Inner>,
    ready: Condvar,
    stats: Mutex<DeliveryStats>,
}

struct Inner {
    /// Ferdig NV12-bilde, tett pakket (Y-plan w*h, så UV-plan w*h/2). `None` = vis «venter»-bildet.
    buffer: Option<FreeThreaded<IMFMediaBuffer>>,
    /// Når bildet ble lagt hit.
    published: Option<Instant>,
    seq: u64,
}

#[derive(Default)]
struct DeliveryStats {
    sum_us: u64,
    count: u64,
}

impl FrameStore {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner { buffer: None, published: None, seq: 0 }),
            ready: Condvar::new(),
            stats: Mutex::new(DeliveryStats::default()),
        }
    }

    /// Lager en tom buffer i riktig størrelse som mottakeren fyller.
    pub fn new_buffer(width: u32, height: u32) -> Result<IMFMediaBuffer> {
        let size = width * height * 3 / 2;
        unsafe {
            let b = MFCreateMemoryBuffer(size)?;
            b.SetCurrentLength(size)?;
            Ok(b)
        }
    }

    /// Mottakeren legger fram et nytt, ferdig utfylt bilde.
    pub fn publish(&self, buffer: IMFMediaBuffer) {
        let mut g = self.inner.lock().unwrap();
        g.buffer = Some(FreeThreaded(buffer));
        g.published = Some(Instant::now());
        g.seq += 1;
        drop(g);
        self.ready.notify_all();
    }

    /// Viser «venter»-bildet (mørkt) igjen, f.eks. når mobilen forsvinner.
    pub fn reset(&self) {
        let mut g = self.inner.lock().unwrap();
        g.buffer = None;
        g.published = None;
        g.seq += 1;
    }

    /// Henter siste bilde. Venter litt på et nytt hvis vi allerede har levert det siste.
    /// Returnerer bufferen (eller `None` for «venter») og sekvensnummeret.
    pub fn latest(&self, last_seq: u64, wait: Duration) -> (Option<IMFMediaBuffer>, u64) {
        let g = self.inner.lock().unwrap();
        let (g, _) = self.ready.wait_timeout_while(g, wait, |i| i.seq == last_seq).unwrap();
        if g.seq != last_seq {
            if let Some(t) = g.published {
                let mut s = self.stats.lock().unwrap();
                s.sum_us += t.elapsed().as_micros() as u64;
                s.count += 1;
            }
        }
        (g.buffer.as_ref().map(|b| b.0.clone()), g.seq)
    }

    /// Snittid (ms) fra et bilde var klart til Windows hentet det, siden forrige kall.
    pub fn take_delivery_ms(&self) -> Option<f64> {
        let mut s = self.stats.lock().unwrap();
        let r = (s.count > 0).then(|| s.sum_us as f64 / s.count as f64 / 1000.0);
        *s = DeliveryStats::default();
        r
    }
}

/// Mørkegrått NV12-bilde mens vi venter på mobilen.
pub fn fill_placeholder(out: &mut [u8], width: u32, height: u32) {
    let y = (width * height) as usize;
    out[..y].fill(32);
    out[y..].fill(128);
}
