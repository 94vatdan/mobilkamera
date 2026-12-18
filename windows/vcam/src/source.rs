//! Media Foundation-kilden (IMFMediaSourceEx) og dens ene videostrøm (IMFMediaStream2).
//! Bygd etter Microsofts VirtualCamera-eksempel, men i Rust.

use crate::frames::FrameStore;
use crate::{FreeThreaded, log};
use crate::receiver::Receiver;
use mobilkamera_shared as shared;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::{E_INVALIDARG, ERROR_SET_NOT_FOUND, S_OK};
use windows::Win32::Media::KernelStreaming::{IKsControl, IKsControl_Impl, KSIDENTIFIER, PINNAME_VIDEO_CAPTURE};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{ComObject, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

const STREAM_ID: u32 = 0;
const FRAME_DURATION_100NS: i64 = 10_000_000 / shared::FPS as i64;

fn pack(a: u32, b: u32) -> u64 {
    ((a as u64) << 32) | b as u64
}

fn nv12_type(width: u32, height: u32, fps: u32) -> Result<IMFMediaType> {
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
        t.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        t.SetUINT32(&MF_MT_DEFAULT_STRIDE, width)?;
        t.SetUINT32(&MF_MT_SAMPLE_SIZE, width * height * 3 / 2)?;
        Ok(t)
    }
}

fn empty_variant() -> PROPVARIANT {
    PROPVARIANT::default()
}

// ======================= Kilden =======================

#[derive(PartialEq, Clone, Copy)]
enum SourceState {
    Stopped,
    Started,
    Shutdown,
}

#[implement(IMFMediaSourceEx, IKsControl, IMFGetService)]
pub struct MediaSource {
    queue: FreeThreaded<IMFMediaEventQueue>,
    descriptor: FreeThreaded<IMFPresentationDescriptor>,
    attributes: FreeThreaded<IMFAttributes>,
    stream: ComObject<MediaStream>,
    state: Mutex<SourceState>,
}

pub fn create_source() -> Result<IMFMediaSourceEx> {
    unsafe {
        let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
        let media_type = nv12_type(shared::WIDTH, shared::HEIGHT, shared::FPS)?;
        let stream_desc = MFCreateStreamDescriptor(STREAM_ID, &[Some(media_type.clone())])?;
        stream_desc.GetMediaTypeHandler()?.SetCurrentMediaType(&media_type)?;
        // Disse attributtene gjør at Windows Frame Server ser strømmen som et vanlig fargekamera.
        stream_desc.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
        stream_desc.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, STREAM_ID)?;
        stream_desc.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
        stream_desc.SetUINT32(&MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES, MFFrameSourceTypes_Color.0 as u32)?;

        let descriptor = MFCreatePresentationDescriptor(Some(&[Some(stream_desc.clone())]))?;
        descriptor.SelectStream(0)?;

        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 4)?;
        let attributes = attributes.ok_or_else(|| windows::core::Error::from(E_INVALIDARG))?;

        let stream = ComObject::new(MediaStream {
            queue: FreeThreaded(MFCreateEventQueue()?),
            descriptor: FreeThreaded(stream_desc),
            source: Mutex::new(None),
            state: Mutex::new(StreamState { running: false, shutdown: false, receiver: None, last_seq: 0 }),
            frames: Arc::new(FrameStore::new()),
        });

        let source = ComObject::new(MediaSource {
            queue: FreeThreaded(MFCreateEventQueue()?),
            descriptor: FreeThreaded(descriptor),
            attributes: FreeThreaded(attributes),
            stream: stream.clone(),
            state: Mutex::new(SourceState::Stopped),
        });
        // Strømmen må kunne svare på GetMediaSource. Syklusen brytes i Shutdown.
        *stream.source.lock().unwrap() = Some(FreeThreaded(source.cast::<IMFMediaSource>()?));
        log("Kamerakilde opprettet");
        Ok(source.into_interface())
    }
}

impl MediaSource {
    fn check(&self) -> Result<SourceState> {
        let s = *self.state.lock().unwrap();
        if s == SourceState::Shutdown { Err(MF_E_SHUTDOWN.into()) } else { Ok(s) }
    }
}

impl IMFMediaEventGenerator_Impl for MediaSource_Impl {
    fn GetEvent(&self, flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> Result<IMFMediaEvent> {
        // Kalles uten lås: GetEvent kan blokkere.
        unsafe { self.queue.GetEvent(flags.0 as u32) }
    }
    fn BeginGetEvent(&self, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
        self.check()?;
        unsafe { self.queue.BeginGetEvent(callback.as_ref(), state.as_ref()) }
    }
    fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
        unsafe { self.queue.EndGetEvent(result.as_ref()) }
    }
    fn QueueEvent(&self, met: u32, ext: *const GUID, hr: HRESULT, value: *const PROPVARIANT) -> Result<()> {
        self.check()?;
        unsafe { self.queue.QueueEventParamVar(met, ext, hr, value) }
    }
}

impl IMFMediaSource_Impl for MediaSource_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        self.check()?;
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }

    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        self.check()?;
        unsafe { self.descriptor.Clone() }
    }

    fn Start(&self, descriptor: Ref<IMFPresentationDescriptor>, time_format: *const GUID, _start: *const PROPVARIANT) -> Result<()> {
        self.check()?;
        if descriptor.is_null() {
            return Err(E_INVALIDARG.into());
        }
        if !time_format.is_null() && unsafe { *time_format } != GUID::zeroed() {
            return Err(MF_E_UNSUPPORTED_TIME_FORMAT.into());
        }
        let stream_unknown: IUnknown = self.stream.to_interface();
        unsafe {
            self.queue.QueueEventParamUnk(MENewStream.0 as u32, &GUID::zeroed(), S_OK, &stream_unknown)?;
            let now = PROPVARIANT::from(MFGetSystemTime());
            self.queue.QueueEventParamVar(MESourceStarted.0 as u32, &GUID::zeroed(), S_OK, &now)?;
        }
        self.stream.start()?;
        *self.state.lock().unwrap() = SourceState::Started;
        log("Kameraet startet av en app");
        Ok(())
    }

    fn Stop(&self) -> Result<()> {
        self.check()?;
        self.stream.stop()?;
        unsafe {
            self.queue.QueueEventParamVar(MESourceStopped.0 as u32, &GUID::zeroed(), S_OK, &empty_variant())?;
        }
        *self.state.lock().unwrap() = SourceState::Stopped;
        log("Kameraet stoppet");
        Ok(())
    }

    fn Pause(&self) -> Result<()> {
        // Et levende kamera kan ikke pauses.
        Err(MF_E_INVALID_STATE_TRANSITION.into())
    }

    fn Shutdown(&self) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        if *state == SourceState::Shutdown {
            return Ok(());
        }
        *state = SourceState::Shutdown;
        drop(state);
        self.stream.shutdown();
        unsafe {
            let _ = self.queue.Shutdown();
        }
        Ok(())
    }
}

impl IMFMediaSourceEx_Impl for MediaSource_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        self.check()?;
        Ok(self.attributes.0.clone())
    }

    fn GetStreamAttributes(&self, id: u32) -> Result<IMFAttributes> {
        self.check()?;
        if id != STREAM_ID {
            return Err(MF_E_INVALIDSTREAMNUMBER.into());
        }
        self.stream.descriptor.cast()
    }

    fn SetD3DManager(&self, _manager: Ref<IUnknown>) -> Result<()> {
        // Fase 1 leverer bilder i vanlig minne. GPU-overføring kommer i fase 2.
        Ok(())
    }
}

impl IMFGetService_Impl for MediaSource_Impl {
    fn GetService(&self, _service: *const GUID, _riid: *const GUID, _ppv: *mut *mut std::ffi::c_void) -> Result<()> {
        Err(MF_E_UNSUPPORTED_SERVICE.into())
    }
}

impl IKsControl_Impl for MediaSource_Impl {
    fn KsProperty(&self, _p: *const KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, returned: *mut u32) -> Result<()> {
        ks_not_found(returned)
    }
    fn KsMethod(&self, _p: *const KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, returned: *mut u32) -> Result<()> {
        ks_not_found(returned)
    }
    fn KsEvent(&self, _p: *const KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, returned: *mut u32) -> Result<()> {
        ks_not_found(returned)
    }
}

/// Vi har ingen egne kamerakontroller ennå. Frame Server forventer da ERROR_SET_NOT_FOUND.
fn ks_not_found(returned: *mut u32) -> Result<()> {
    if !returned.is_null() {
        unsafe { *returned = 0 };
    }
    Err(ERROR_SET_NOT_FOUND.to_hresult().into())
}

// ======================= Strømmen =======================

struct StreamState {
    running: bool,
    shutdown: bool,
    receiver: Option<Receiver>,
    last_seq: u64,
}

#[implement(IMFMediaStream2, IKsControl)]
pub struct MediaStream {
    queue: FreeThreaded<IMFMediaEventQueue>,
    descriptor: FreeThreaded<IMFStreamDescriptor>,
    source: Mutex<Option<FreeThreaded<IMFMediaSource>>>,
    state: Mutex<StreamState>,
    frames: Arc<FrameStore>,
}

impl MediaStream {
    fn check(&self) -> Result<()> {
        if self.state.lock().unwrap().shutdown { Err(MF_E_SHUTDOWN.into()) } else { Ok(()) }
    }

    fn start(&self) -> Result<()> {
        let mut st = self.state.lock().unwrap();
        if st.receiver.is_none() {
            st.receiver = Some(Receiver::start(self.frames.clone(), shared::WIDTH, shared::HEIGHT));
            let _ = std::fs::write(shared::in_use_file(), b"1");
        }
        st.running = true;
        drop(st);
        unsafe { self.queue.QueueEventParamVar(MEStreamStarted.0 as u32, &GUID::zeroed(), S_OK, &empty_variant()) }
    }

    fn stop(&self) -> Result<()> {
        let receiver = {
            let mut st = self.state.lock().unwrap();
            st.running = false;
            st.receiver.take()
        };
        drop(receiver); // stopper tråden og sender STOP til mobilen
        let _ = std::fs::remove_file(shared::in_use_file());
        unsafe { self.queue.QueueEventParamVar(MEStreamStopped.0 as u32, &GUID::zeroed(), S_OK, &empty_variant()) }
    }

    fn shutdown(&self) {
        let receiver = {
            let mut st = self.state.lock().unwrap();
            st.shutdown = true;
            st.running = false;
            st.receiver.take()
        };
        drop(receiver);
        let _ = std::fs::remove_file(shared::in_use_file());
        *self.source.lock().unwrap() = None;
        unsafe {
            let _ = self.queue.Shutdown();
        }
    }

    /// Lager ett NV12-bilde av det siste vi har fått fra mobilen.
    /// Bufferen er allerede utfylt av mottakeren, så her kopieres ingenting.
    fn make_sample(&self) -> Result<IMFSample> {
        unsafe {
            let last = self.state.lock().unwrap().last_seq;
            // Vent kort på et nytt bilde, ellers gjentas det forrige (bildet fryser aldri appen).
            let (buffer, seq) = self.frames.latest(last, Duration::from_millis(40));
            self.state.lock().unwrap().last_seq = seq;
            let buffer = match buffer {
                Some(b) => b,
                None => {
                    let b = FrameStore::new_buffer(shared::WIDTH, shared::HEIGHT)?;
                    let size = (shared::WIDTH * shared::HEIGHT * 3 / 2) as usize;
                    let mut ptr = std::ptr::null_mut();
                    b.Lock(&mut ptr, None, None)?;
                    crate::frames::fill_placeholder(std::slice::from_raw_parts_mut(ptr, size), shared::WIDTH, shared::HEIGHT);
                    b.Unlock()?;
                    b
                }
            };

            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(MFGetSystemTime())?;
            sample.SetSampleDuration(FRAME_DURATION_100NS)?;
            Ok(sample)
        }
    }
}

impl IMFMediaEventGenerator_Impl for MediaStream_Impl {
    fn GetEvent(&self, flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> Result<IMFMediaEvent> {
        unsafe { self.queue.GetEvent(flags.0 as u32) }
    }
    fn BeginGetEvent(&self, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
        self.check()?;
        unsafe { self.queue.BeginGetEvent(callback.as_ref(), state.as_ref()) }
    }
    fn EndGetEvent(&self, result: Ref<IMFAsyncResult>) -> Result<IMFMediaEvent> {
        unsafe { self.queue.EndGetEvent(result.as_ref()) }
    }
    fn QueueEvent(&self, met: u32, ext: *const GUID, hr: HRESULT, value: *const PROPVARIANT) -> Result<()> {
        self.check()?;
        unsafe { self.queue.QueueEventParamVar(met, ext, hr, value) }
    }
}

impl IMFMediaStream_Impl for MediaStream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        self.check()?;
        self.source.lock().unwrap().as_ref().map(|s| s.0.clone()).ok_or_else(|| MF_E_SHUTDOWN.into())
    }

    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        self.check()?;
        Ok(self.descriptor.0.clone())
    }

    fn RequestSample(&self, token: Ref<IUnknown>) -> Result<()> {
        self.check()?;
        if !self.state.lock().unwrap().running {
            return Err(MF_E_MEDIA_SOURCE_WRONGSTATE.into());
        }
        let sample = self.make_sample()?;
        unsafe {
            if let Some(t) = token.as_ref() {
                sample.SetUnknown(&MFSampleExtension_Token, t)?;
            }
            self.queue.QueueEventParamUnk(MEMediaSample.0 as u32, &GUID::zeroed(), S_OK, &sample)
        }
    }
}

impl IMFMediaStream2_Impl for MediaStream_Impl {
    fn SetStreamState(&self, value: MF_STREAM_STATE) -> Result<()> {
        self.check()?;
        let running = value == MF_STREAM_STATE_RUNNING;
        if running == self.state.lock().unwrap().running {
            return Ok(());
        }
        if running { self.start() } else { self.stop() }
    }

    fn GetStreamState(&self) -> Result<MF_STREAM_STATE> {
        self.check()?;
        Ok(if self.state.lock().unwrap().running { MF_STREAM_STATE_RUNNING } else { MF_STREAM_STATE_STOPPED })
    }
}

impl IKsControl_Impl for MediaStream_Impl {
    fn KsProperty(&self, _p: *const KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, returned: *mut u32) -> Result<()> {
        ks_not_found(returned)
    }
    fn KsMethod(&self, _p: *const KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, returned: *mut u32) -> Result<()> {
        ks_not_found(returned)
    }
    fn KsEvent(&self, _p: *const KSIDENTIFIER, _pl: u32, _d: *mut core::ffi::c_void, _dl: u32, returned: *mut u32) -> Result<()> {
        ks_not_found(returned)
    }
}

