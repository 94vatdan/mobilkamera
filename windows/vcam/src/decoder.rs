//! H.264 → NV12 med Windows' innebygde H.264-dekoder (Media Foundation MFT).
//!
//! Helst på skjermkortets videoblokk (D3D11/DXVA), så prosessoren nesten ikke
//! merker det. Støtter ikke maskinen det, dekodes det på prosessoren som før.

use windows::Win32::Foundation::{E_NOTIMPL, HMODULE};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Interface, Result};

pub struct Decoder {
    mft: IMFTransform,
    out_width: u32,
    out_height: u32,
    out_stride: u32,
    /// Høyden på Y-planet i bufferen (kan være 1088 for 1080p).
    out_plane_height: u32,
    /// Holdes i live så lenge dekoderen bruker skjermkortet.
    _manager: Option<IMFDXGIDeviceManager>,
    /// Skjermkort-enheten, for å kopiere ferdige bilder ut til vanlig minne.
    d3d: Option<(ID3D11Device, ID3D11DeviceContext)>,
    /// Gjenbrukt «staging»-tekstur som skjermkortet kopierer hvert bilde til.
    staging: Option<(ID3D11Texture2D, D3D11_TEXTURE2D_DESC)>,
    hardware: bool,
}

fn pack(a: u32, b: u32) -> u64 {
    ((a as u64) << 32) | b as u64
}

/// Lager en D3D11-enhet med videostøtte og en DXGI-enhetsbehandler dekoderen kan bruke.
fn create_d3d_manager() -> Result<(IMFDXGIDeviceManager, ID3D11Device, ID3D11DeviceContext)> {
    unsafe {
        let levels: [D3D_FEATURE_LEVEL; 4] =
            [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
        let device = device.ok_or(windows::core::Error::from(E_NOTIMPL))?;
        let context = context.ok_or(windows::core::Error::from(E_NOTIMPL))?;
        // Dekoderen bruker enheten fra flere tråder.
        if let Ok(mt) = context.cast::<ID3D11Multithread>() {
            let _ = mt.SetMultithreadProtected(true);
        }
        let mut token = 0u32;
        let mut manager: Option<IMFDXGIDeviceManager> = None;
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager = manager.ok_or(windows::core::Error::from(E_NOTIMPL))?;
        manager.ResetDevice(&device, token)?;
        Ok((manager, device, context))
    }
}

impl Decoder {
    /// `hardware`: prøv skjermkortet. Feiler det, returneres feilen (kalleren prøver da uten).
    pub fn new(width: u32, height: u32, fps: u32, hardware: bool) -> Result<Self> {
        unsafe {
            let mft: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
            let attrs = mft.GetAttributes().ok();
            if let Some(a) = &attrs {
                let _ = a.SetUINT32(&CODECAPI_AVLowLatencyMode, 1);
            }

            let mut manager = None;
            let mut d3d = None;
            if hardware {
                let aware = attrs.as_ref().and_then(|a| a.GetUINT32(&MF_SA_D3D11_AWARE).ok()).unwrap_or(0) != 0;
                if !aware {
                    return Err(E_NOTIMPL.into());
                }
                let (m, dev, ctx) = create_d3d_manager()?;
                mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, m.as_raw() as usize)?;
                manager = Some(m);
                d3d = Some((dev, ctx));
            }

            let input = MFCreateMediaType()?;
            input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            input.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
            input.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
            input.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            mft.SetInputType(0, &input, 0)?;

            let mut dec = Self {
                mft,
                out_width: width,
                out_height: height,
                out_stride: width,
                out_plane_height: height,
                _manager: manager,
                d3d,
                staging: None,
                hardware,
            };
            dec.select_nv12_output()?;
            dec.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            dec.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(dec)
        }
    }

    pub fn is_hardware(&self) -> bool {
        self.hardware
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

    fn emit(&mut self, sample: &IMFSample, on_frame: &mut impl FnMut(&[u8], &[u8], usize, u32, u32)) -> Result<()> {
        unsafe {
            let buffer = sample.GetBufferByIndex(0)?;
            // Skjermkort-bilde: kopier selv til en staging-tekstur og les den.
            if let Ok(dxgi) = buffer.cast::<IMFDXGIBuffer>() {
                return self.emit_texture(&dxgi, on_frame);
            }
            // Vanlige 2D-buffere leses direkte med riktig pitch.
            if let Ok(b2d) = buffer.cast::<IMF2DBuffer>() {
                let mut scan0 = std::ptr::null_mut();
                let mut pitch = 0i32;
                if b2d.Lock2D(&mut scan0, &mut pitch).is_ok() {
                    if pitch > 0 {
                        let stride = pitch as usize;
                        let plane_h = texture_height(&buffer).unwrap_or(self.out_plane_height) as usize;
                        let y = std::slice::from_raw_parts(scan0, stride * plane_h);
                        let uv = std::slice::from_raw_parts(scan0.add(stride * plane_h), stride * plane_h / 2);
                        on_frame(y, uv, stride, self.out_width, self.out_height);
                    }
                    b2d.Unlock2D()?;
                    return Ok(());
                }
            }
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

impl Decoder {
    /// Kopierer dekoderens tekstur (riktig del av tekstur-arrayen) til en CPU-lesbar
    /// staging-tekstur og gir Y- og UV-planet videre.
    unsafe fn emit_texture(
        &mut self,
        dxgi: &IMFDXGIBuffer,
        on_frame: &mut impl FnMut(&[u8], &[u8], usize, u32, u32),
    ) -> Result<()> {
        unsafe {
            let (_, ctx) = self.d3d.clone().ok_or(windows::core::Error::from(E_NOTIMPL))?;
            let mut raw = std::ptr::null_mut();
            dxgi.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
            let tex = ID3D11Texture2D::from_raw(raw);
            let index = dxgi.GetSubresourceIndex()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);

            let fits = matches!(&self.staging, Some((_, d)) if d.Width == desc.Width && d.Height == desc.Height && d.Format == desc.Format);
            if !fits {
                let sd = D3D11_TEXTURE2D_DESC {
                    Width: desc.Width,
                    Height: desc.Height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: desc.Format,
                    SampleDesc: desc.SampleDesc,
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let (dev, _) = self.d3d.as_ref().unwrap();
                let mut t = None;
                dev.CreateTexture2D(&sd, None, Some(&mut t))?;
                self.staging = Some((t.ok_or(windows::core::Error::from(E_NOTIMPL))?, sd));
            }
            let (staging, sd) = self.staging.as_ref().unwrap();
            // Kildens del i arrayen er (mip 0, element `index`): subressurs = index * mip-nivåer.
            let src_sub = index;
            ctx.CopySubresourceRegion(staging, 0, 0, 0, 0, &tex, src_sub, None);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let stride = mapped.RowPitch as usize;
            let plane_h = sd.Height as usize;
            let base = mapped.pData as *const u8;
            let y = std::slice::from_raw_parts(base, stride * plane_h);
            let uv = std::slice::from_raw_parts(base.add(stride * plane_h), stride * plane_h / 2);
            on_frame(y, uv, stride, self.out_width, self.out_height);
            ctx.Unmap(staging, 0);
            Ok(())
        }
    }
}

/// Høyden på teksturen bak et skjermkort-bilde (UV-planet ligger rett etter så mange rader).
fn texture_height(buffer: &IMFMediaBuffer) -> Option<u32> {
    unsafe {
        let dxgi = buffer.cast::<IMFDXGIBuffer>().ok()?;
        let mut raw = std::ptr::null_mut();
        dxgi.GetResource(&ID3D11Texture2D::IID, &mut raw).ok()?;
        let tex = ID3D11Texture2D::from_raw(raw);
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        tex.GetDesc(&mut desc);
        Some(desc.Height)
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
