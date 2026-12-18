//! H.264 → NV12 med Windows' innebygde H.264-dekoder (Media Foundation MFT).
//!
//! Fase 1: dekoderen kjører uten D3D-enhet. Fase 2 flytter dekodingen helt
//! over på GPU-ens videoblokk (D3D11), slik planen beskriver.

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::Result;

pub struct Decoder {
    mft: IMFTransform,
    out_width: u32,
    out_height: u32,
    out_stride: u32,
    /// Høyden på Y-planet i bufferen (kan være 1088 for 1080p).
    out_plane_height: u32,
}

fn pack(a: u32, b: u32) -> u64 {
    ((a as u64) << 32) | b as u64
}

impl Decoder {
    pub fn new(width: u32, height: u32, fps: u32) -> Result<Self> {
        unsafe {
            let mft: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(attrs) = mft.GetAttributes() {
                let _ = attrs.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
            }

            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            input.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
            input.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
            input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            mft.SetInputType(0, &input, 0)?;

            let mut dec = Self { mft, out_width: width, out_height: height, out_stride: width, out_plane_height: height };
            dec.select_nv12_output()?;
            dec.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            dec.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(dec)
        }
    }

    /// Velger NV12 som utformat og leser av bildestørrelse og stride.
    fn select_nv12_output(&mut self) -> Result<()> {
        unsafe {
            let mut i = 0;
            loop {
                let t = self.mft.GetOutputAvailableType(0, i)?; // feiler med MF_E_NO_MORE_TYPES til slutt
                if t.GetGUID(&MF_MT_SUBTYPE)? == MFVideoFormat_NV12 {
                    self.mft.SetOutputType(0, &t, 0)?;
                    break;
                }
                i += 1;
            }
            let cur = self.mft.GetOutputCurrentType(0)?;
            let size = cur.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (w, h) = ((size >> 32) as u32, size as u32);
            self.out_plane_height = h;
            self.out_width = w;
            self.out_height = visible_height(h);
            self.out_stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(w as i32).unsigned_abs();
            Ok(())
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.out_width, self.out_height)
    }

    /// Mater inn én tilgangsenhet (Annex-B) og kaller `on_frame` for hvert ferdige bilde.
    /// `on_frame` får (Y-plan, UV-plan, stride, bredde, høyde).
    pub fn decode(&mut self, data: &[u8], pts_us: i64, mut on_frame: impl FnMut(&[u8], &[u8], usize, u32, u32)) -> Result<()> {
        unsafe {
            let sample = MFCreateSample()?;
            let buffer = MFCreateMemoryBuffer(data.len() as u32)?;
            let mut ptr = std::ptr::null_mut();
            buffer.Lock(&mut ptr, None, None)?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(data.len() as u32)?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(pts_us * 10)?;
            self.mft.ProcessInput(0, &sample, 0)?;

            loop {
                let info = self.mft.GetOutputStreamInfo(0)?;
                let provides = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32) != 0;
                let out_sample = if provides {
                    None
                } else {
                    let s = MFCreateSample()?;
                    s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize)?)?;
                    Some(s)
                };
                let mut out = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(out_sample),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let hr = self.mft.ProcessOutput(0, &mut out, &mut status);
                let produced = std::mem::ManuallyDrop::take(&mut out[0].pSample);
                drop(std::mem::ManuallyDrop::take(&mut out[0].pEvents));

                match hr {
                    Ok(()) => {
                        if let Some(s) = produced {
                            self.emit(&s, &mut on_frame)?;
                        }
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        self.select_nv12_output()?;
                    }
                    Err(e) => return Err(e),
                }
            }
        }
    }

    fn emit(&self, sample: &IMFSample, on_frame: &mut impl FnMut(&[u8], &[u8], usize, u32, u32)) -> Result<()> {
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let mut ptr = std::ptr::null_mut();
            let mut len = 0u32;
            buffer.Lock(&mut ptr, None, Some(&mut len))?;
            let all = std::slice::from_raw_parts(ptr, len as usize);
            let stride = self.out_stride as usize;
            let y_size = stride * self.out_plane_height as usize;
            if all.len() >= y_size + y_size / 2 {
                let (y, uv) = all.split_at(y_size);
                on_frame(y, uv, stride, self.out_width, self.out_height);
            }
            buffer.Unlock()?;
            Ok(())
        }
    }
}

/// H.264 koder 1080p som 1088 (hele 16-blokker). Den synlige høyden er da 1080.
fn visible_height(coded: u32) -> u32 {
    if coded == 1088 { 1080 } else { coded }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe {
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
            let _ = self.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0);
        }
    }
}
