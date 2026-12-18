//! Siste dekodede bilde, delt mellom mottakertråden og kamerastrømmen.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

pub struct FrameStore {
    inner: Mutex<Inner>,
    ready: Condvar,
}

struct Inner {
    /// NV12, tett pakket: Y-plan (w*h) etterfulgt av UV-plan (w*h/2).
    data: Vec<u8>,
    seq: u64,
}

impl FrameStore {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            inner: Mutex::new(Inner { data: placeholder(width, height), seq: 0 }),
            ready: Condvar::new(),
        }
    }

    /// Mottakeren skriver et nytt bilde.
    pub fn publish(&self, fill: impl FnOnce(&mut [u8])) {
        let mut g = self.inner.lock().unwrap();
        fill(&mut g.data);
        g.seq += 1;
        drop(g);
        self.ready.notify_all();
    }

    /// Viser «venter»-bildet (mørkt) igjen, f.eks. når mobilen forsvinner.
    pub fn reset(&self, width: u32, height: u32) {
        let mut g = self.inner.lock().unwrap();
        g.data = placeholder(width, height);
        g.seq += 1;
    }

    /// Kopierer siste bilde til `out`. Venter litt på et nytt bilde hvis vi allerede har levert det siste.
    /// Returnerer sekvensnummeret for bildet som ble kopiert.
    pub fn copy_latest(&self, last_seq: u64, wait: Duration, out: &mut [u8]) -> u64 {
        let g = self.inner.lock().unwrap();
        let (g, _) = self.ready.wait_timeout_while(g, wait, |i| i.seq == last_seq).unwrap();
        let n = out.len().min(g.data.len());
        out[..n].copy_from_slice(&g.data[..n]);
        g.seq
    }
}

/// Mørkegrått bilde mens vi venter på mobilen.
fn placeholder(width: u32, height: u32) -> Vec<u8> {
    let y = (width * height) as usize;
    let mut v = vec![32u8; y + y / 2];
    v[y..].fill(128);
    v
}
