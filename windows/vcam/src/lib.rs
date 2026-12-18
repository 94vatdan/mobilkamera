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
        // Windows' kameratjeneste holder DLL-en lastet til PC-en starter på nytt.
        // Har oppdateringen lagt inn en nyere versjon, sender vi videre til den,
        // så nye versjoner virker uten omstart.
        if let Some(newer) = newer_version() {
            return newer(rclsid, riid, ppv);
        }
        let factory: IClassFactory = Factory.into();
        factory.query(riid, ppv)
    }
}

type GetClassObjectFn = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;

/// Filnavnet denne DLL-en har når den er lagt inn som en bestemt versjon.
fn own_versioned_name() -> String {
    format!("mobilkamera_vcam-{}.dll", env!("CARGO_PKG_VERSION"))
}

/// Leser `vcam-current.txt` (skrevet av oppdateringen). Peker den på en annen versjon
/// enn denne, lastes den og dens `DllGetClassObject` returneres.
fn newer_version() -> Option<GetClassObjectFn> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::core::{PCWSTR, s};

    let dir = mobilkamera_shared::app_dir();
    let name = std::fs::read_to_string(dir.join("vcam-current.txt")).ok()?;
    let name = name.trim();
    if name == own_versioned_name() {
        return None;
    }
    // Bare våre egne filer i app-mappen, aldri en vilkårlig sti.
    let version = name.strip_prefix("mobilkamera_vcam-")?.strip_suffix(".dll")?;
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let path = dir.join(name);
    if !path.is_file() {
        return None;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let module = LoadLibraryW(PCWSTR(wide.as_ptr()))
            .inspect_err(|e| log(&format!("Kunne ikke laste {name}: {e}")))
            .ok()?;
        let f = GetProcAddress(module, s!("DllGetClassObject"))?;
        log(&format!("Bruker nyere kameraversjon {version}"));
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, GetClassObjectFn>(f))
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
