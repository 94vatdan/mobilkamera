//! Frame Server lager ikke kamerakilden direkte. Den ber COM om en `IMFActivate`
//! og kaller `ActivateObject` for å få selve kilden. Attributtene delegeres til en
//! vanlig Media Foundation-attributtlagring.
use std::ffi::c_void;
use std::sync::Mutex;

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{BOOL, GUID, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement};

use crate::{FreeThreaded, log, source};

#[implement(IMFActivate)]
pub struct Activate {
    attrs: FreeThreaded<IMFAttributes>,
    source: Mutex<Option<FreeThreaded<IMFMediaSourceEx>>>,
}

impl Activate {
    pub fn new() -> Result<IMFActivate> {
        let mut attrs = None;
        unsafe { MFCreateAttributes(&mut attrs, 1)? };
        let attrs = attrs.ok_or(windows::Win32::Foundation::E_UNEXPECTED)?;
        Ok(Activate { attrs: FreeThreaded(attrs), source: Mutex::new(None) }.into())
    }
}

/// Kaller samme metode på den indre attributtlagringen via vtabellen.
macro_rules! fwd {
    ($self:ident . $m:ident ( $($a:expr),* )) => {
        unsafe { (Interface::vtable(&*$self.attrs).$m)(Interface::as_raw(&*$self.attrs), $($a),*).ok() }
    };
}
macro_rules! fwd_out {
    ($self:ident . $m:ident ( $($a:expr),* ) -> $t:ty) => {{
        let mut out: $t = Default::default();
        unsafe { (Interface::vtable(&*$self.attrs).$m)(Interface::as_raw(&*$self.attrs), $($a,)* &mut out).ok()? };
        Ok(out)
    }};
}

impl IMFAttributes_Impl for Activate_Impl {
    fn GetItem(&self, k: *const GUID, v: *mut PROPVARIANT) -> Result<()> { fwd!(self.GetItem(k, v)) }
    fn GetItemType(&self, k: *const GUID) -> Result<MF_ATTRIBUTE_TYPE> { fwd_out!(self.GetItemType(k) -> MF_ATTRIBUTE_TYPE) }
    fn CompareItem(&self, k: *const GUID, v: *const PROPVARIANT) -> Result<BOOL> { fwd_out!(self.CompareItem(k, v) -> BOOL) }
    fn Compare(&self, t: Ref<IMFAttributes>, m: MF_ATTRIBUTES_MATCH_TYPE) -> Result<BOOL> {
        let raw: *mut c_void = unsafe { core::mem::transmute_copy(&t) };
        fwd_out!(self.Compare(raw, m) -> BOOL)
    }
    fn GetUINT32(&self, k: *const GUID) -> Result<u32> { fwd_out!(self.GetUINT32(k) -> u32) }
    fn GetUINT64(&self, k: *const GUID) -> Result<u64> { fwd_out!(self.GetUINT64(k) -> u64) }
    fn GetDouble(&self, k: *const GUID) -> Result<f64> { fwd_out!(self.GetDouble(k) -> f64) }
    fn GetGUID(&self, k: *const GUID) -> Result<GUID> { fwd_out!(self.GetGUID(k) -> GUID) }
    fn GetStringLength(&self, k: *const GUID) -> Result<u32> { fwd_out!(self.GetStringLength(k) -> u32) }
    fn GetString(&self, k: *const GUID, s: PWSTR, n: u32, l: *mut u32) -> Result<()> { fwd!(self.GetString(k, s, n, l)) }
    fn GetAllocatedString(&self, k: *const GUID, s: *mut PWSTR, l: *mut u32) -> Result<()> { fwd!(self.GetAllocatedString(k, s, l)) }
    fn GetBlobSize(&self, k: *const GUID) -> Result<u32> { fwd_out!(self.GetBlobSize(k) -> u32) }
    fn GetBlob(&self, k: *const GUID, b: *mut u8, n: u32, l: *mut u32) -> Result<()> { fwd!(self.GetBlob(k, b, n, l)) }
    fn GetAllocatedBlob(&self, k: *const GUID, b: *mut *mut u8, n: *mut u32) -> Result<()> { fwd!(self.GetAllocatedBlob(k, b, n)) }
    fn GetUnknown(&self, k: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> Result<()> { fwd!(self.GetUnknown(k, riid, ppv)) }
    fn SetItem(&self, k: *const GUID, v: *const PROPVARIANT) -> Result<()> { fwd!(self.SetItem(k, v)) }
    fn DeleteItem(&self, k: *const GUID) -> Result<()> { fwd!(self.DeleteItem(k)) }
    fn DeleteAllItems(&self) -> Result<()> { fwd!(self.DeleteAllItems()) }
    fn SetUINT32(&self, k: *const GUID, v: u32) -> Result<()> { fwd!(self.SetUINT32(k, v)) }
    fn SetUINT64(&self, k: *const GUID, v: u64) -> Result<()> { fwd!(self.SetUINT64(k, v)) }
    fn SetDouble(&self, k: *const GUID, v: f64) -> Result<()> { fwd!(self.SetDouble(k, v)) }
    fn SetGUID(&self, k: *const GUID, v: *const GUID) -> Result<()> { fwd!(self.SetGUID(k, v)) }
    fn SetString(&self, k: *const GUID, v: &PCWSTR) -> Result<()> { fwd!(self.SetString(k, *v)) }
    fn SetBlob(&self, k: *const GUID, b: *const u8, n: u32) -> Result<()> { fwd!(self.SetBlob(k, b, n)) }
    fn SetUnknown(&self, k: *const GUID, u: Ref<IUnknown>) -> Result<()> {
        let raw: *mut c_void = unsafe { core::mem::transmute_copy(&u) };
        fwd!(self.SetUnknown(k, raw))
    }
    fn LockStore(&self) -> Result<()> { fwd!(self.LockStore()) }
    fn UnlockStore(&self) -> Result<()> { fwd!(self.UnlockStore()) }
    fn GetCount(&self) -> Result<u32> { fwd_out!(self.GetCount() -> u32) }
    fn GetItemByIndex(&self, i: u32, k: *mut GUID, v: *mut PROPVARIANT) -> Result<()> { fwd!(self.GetItemByIndex(i, k, v)) }
    fn CopyAllItems(&self, d: Ref<IMFAttributes>) -> Result<()> {
        let raw: *mut c_void = unsafe { core::mem::transmute_copy(&d) };
        fwd!(self.CopyAllItems(raw))
    }
}

impl IMFActivate_Impl for Activate_Impl {
    fn ActivateObject(&self, riid: *const GUID, ppv: *mut *mut c_void) -> Result<()> {
        if ppv.is_null() || riid.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }
        let mut guard = self.source.lock().unwrap();
        if guard.is_none() {
            let src = source::create_source().inspect_err(|e| log(&format!("Kunne ikke lage kamerakilde: {e}")))?;
            *guard = Some(FreeThreaded(src));
        }
        unsafe { guard.as_ref().unwrap().query(riid, ppv).ok() }
    }

    fn ShutdownObject(&self) -> Result<()> {
        if let Some(src) = self.source.lock().unwrap().take() {
            let _ = unsafe { src.Shutdown() };
        }
        Ok(())
    }

    fn DetachObject(&self) -> Result<()> {
        self.source.lock().unwrap().take();
        Ok(())
    }
}
