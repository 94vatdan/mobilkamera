//! Finner mobilen på nettet med Windows' innebygde mDNS (DnsServiceBrowse).
//! Mobilen annonserer `_mobilkamera._tcp`. Adressen skrives til phone.txt,
//! der kamera-DLL-en leser den.

use mobilkamera_shared as shared;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::NetworkManagement::Dns::*;
use windows::core::{PWSTR, w};

const DNS_REQUEST_PENDING: i32 = 9506;

#[derive(Clone, Debug)]
pub struct Phone {
    pub name: String,
    pub addr: SocketAddr,
}

/// Navn på tjenester vi har sett (fra browse) og ferdig oppslåtte mobiler (fra resolve).
static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
static FOUND: Mutex<Vec<Phone>> = Mutex::new(Vec::new());

/// Gjeldende mobil (vises i tray-menyen).
pub static CURRENT: Mutex<Option<Phone>> = Mutex::new(None);

unsafe fn pwstr_to_string(p: PWSTR) -> String {
    if p.is_null() { String::new() } else { unsafe { p.to_string().unwrap_or_default() } }
}

unsafe extern "system" fn on_browse(_status: u32, _ctx: *const core::ffi::c_void, records: *const DNS_RECORDW) {
    let mut r = records;
    while !r.is_null() {
        unsafe {
            let rec = &*r;
            if rec.wType == DNS_TYPE_PTR.0 {
                let instance = pwstr_to_string(rec.Data.PTR.pNameHost);
                if !instance.is_empty() {
                    let mut seen = SEEN.lock().unwrap();
                    if !seen.contains(&instance) {
                        seen.push(instance);
                    }
                }
            }
            r = rec.pNext;
        }
    }
    if !records.is_null() {
        unsafe { DnsFree(Some(records as *const _), DnsFreeRecordList) };
    }
}

unsafe extern "system" fn on_resolve(_status: u32, _ctx: *const core::ffi::c_void, inst: *const DNS_SERVICE_INSTANCE) {
    if inst.is_null() {
        return;
    }
    unsafe {
        let i = &*inst;
        if !i.ip4Address.is_null() && i.wPort != 0 {
            // ip4Address er i nettverks-byterekkefølge.
            let ip = Ipv4Addr::from(u32::from_be(*i.ip4Address));
            let name = pwstr_to_string(i.pszInstanceName);
            let name = name.split("._mobilkamera").next().unwrap_or(&name).to_string();
            FOUND.lock().unwrap().push(Phone { name, addr: SocketAddr::V4(SocketAddrV4::new(ip, i.wPort)) });
        }
        DnsServiceFreeInstance(inst);
    }
}

/// Ett søk: leter i `wait`, og slår opp adressen til det vi fant.
fn scan(wait: Duration) -> Vec<Phone> {
    SEEN.lock().unwrap().clear();
    FOUND.lock().unwrap().clear();
    unsafe {
        let req = DNS_SERVICE_BROWSE_REQUEST {
            Version: DNS_QUERY_REQUEST_VERSION1.0,
            InterfaceIndex: 0,
            QueryName: w!("_mobilkamera._tcp.local"),
            Anonymous: DNS_SERVICE_BROWSE_REQUEST_0 { pBrowseCallback: Some(on_browse) },
            pQueryContext: std::ptr::null_mut(),
        };
        let mut cancel = DNS_SERVICE_CANCEL::default();
        if DnsServiceBrowse(&req, &mut cancel) != DNS_REQUEST_PENDING {
            return Vec::new();
        }
        std::thread::sleep(wait);
        let _ = DnsServiceBrowseCancel(&cancel);

        let names: Vec<String> = SEEN.lock().unwrap().clone();
        for name in names {
            let mut wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
            let req = DNS_SERVICE_RESOLVE_REQUEST {
                Version: DNS_QUERY_REQUEST_VERSION1.0,
                InterfaceIndex: 0,
                QueryName: PWSTR(wide.as_mut_ptr()),
                pResolveCompletionCallback: Some(on_resolve),
                pQueryContext: std::ptr::null_mut(),
            };
            let mut cancel = DNS_SERVICE_CANCEL::default();
            if DnsServiceResolve(&req, &mut cancel) == DNS_REQUEST_PENDING {
                std::thread::sleep(Duration::from_secs(2));
                let _ = DnsServiceResolveCancel(&cancel);
            }
        }
    }
    FOUND.lock().unwrap().clone()
}

/// Kjører for alltid i en egen tråd. Søker ofte til mobilen er funnet, og sjeldnere etterpå
/// (i tilfelle mobilen får ny IP-adresse).
pub fn run(on_change: impl Fn()) {
    // Start med det vi visste sist.
    if let Some(addr) = shared::read_phone_addr() {
        *CURRENT.lock().unwrap() = Some(Phone { name: "Mobil".into(), addr });
        on_change();
    }
    loop {
        let phones = scan(Duration::from_secs(3));
        if let Some(phone) = choose(&phones) {
            let changed = CURRENT.lock().unwrap().as_ref().map(|c| c.addr != phone.addr || c.name != phone.name).unwrap_or(true);
            if changed {
                if let Err(e) = shared::write_phone_addr(phone.addr) {
                    shared::log("app", &format!("Kunne ikke skrive phone.txt: {e}"));
                }
                shared::log("app", &format!("Fant mobil: {} på {}", phone.name, phone.addr));
                *CURRENT.lock().unwrap() = Some(phone);
                on_change();
            }
        }
        let known = CURRENT.lock().unwrap().is_some();
        std::thread::sleep(Duration::from_secs(if known { 60 } else { 5 }));
    }
}

/// Finnes flere mobiler, beholdes den vi brukte sist (fase 1 har ikke valg i menyen ennå).
fn choose(phones: &[Phone]) -> Option<Phone> {
    let current = CURRENT.lock().unwrap().clone();
    if let Some(c) = &current {
        if let Some(p) = phones.iter().find(|p| p.name == c.name || p.addr.ip() == c.addr.ip()) {
            return Some(p.clone());
        }
    }
    phones.first().cloned()
}
