//! Mobilkamera – virtuelt kamera for Windows 11 (Media Foundation).
//!
//! Windows Frame Server laster denne DLL-en først når en app (Discord, Teams …)
//! åpner kameraet. Da kobler den seg til mobilen, dekoder H.264 og leverer
//! NV12-bilder. Når appen lukker kameraet, stopper alt, også kameraet på mobilen.
#![cfg(windows)]
#![allow(non_snake_case)]

mod activate;
mod decoder;
mod frames;
mod receiver;
mod source;

use std::ffi::c_void;
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, E_POINTER, S_FALSE};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::core::{BOOL, GUID, HRESULT, IUnknown, Interface, Ref, Result, implement};

pub const CLSID_MOBILKAMERA: GUID = GUID::from_u128(mobilkamera_shared::VCAM_CLSID);

pub(crate) fn log(msg: &str) {
    mobilkamera_shared::log("vcam", msg);
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
        if object.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *object = std::ptr::null_mut() };
        if !outer.is_null() {
            return Err(windows::Win32::Foundation::CLASS_E_NOAGGREGATION.into());
        }
        let activate = activate::Activate::new().inspect_err(|e| log(&format!("Kunne ikke lage aktivator: {e}")))?;
        unsafe { activate.query(iid, object).ok() }
    }

    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(())
    }
}

/// COM henter klassefabrikken herfra.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(rclsid: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    unsafe {
        *ppv = std::ptr::null_mut();
        if *rclsid != CLSID_MOBILKAMERA {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory.into();
        factory.query(riid, ppv)
    }
}

/// DLL-en blir liggende lastet så lenge Frame Server vil. Det er trygt og enkelt.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

/// Media Foundation-objektene vi bruker (hendelseskøer, beskrivelser, attributter)
/// er laget med MFCreate* og er trådsikre (free-threaded), men windows-rs kan ikke vite det.
pub(crate) struct FreeThreaded<T>(pub T);
unsafe impl<T> Send for FreeThreaded<T> {}
unsafe impl<T> Sync for FreeThreaded<T> {}
impl<T> std::ops::Deref for FreeThreaded<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
