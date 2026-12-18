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
/// Mobil koblet til med kabel. Går foran Wi-Fi.
static USB: Mutex<Option<Phone>> = Mutex::new(None);
/// Siste mobil funnet på Wi-Fi, så vi kan gå tilbake til den når kabelen trekkes ut.
static WIFI: Mutex<Option<Phone>> = Mutex::new(None);

/// Gjør `phone` til gjeldende mobil og forteller kamera-DLL-en det (phone.txt).
fn set_current(phone: Option<Phone>, on_change: &impl Fn()) {
    let changed = {
        let cur = CURRENT.lock().unwrap();
        match (&*cur, &phone) {
            (Some(c), Some(p)) => c.addr != p.addr || c.name != p.name,
            (None, None) => false,
            _ => true,
        }
    };
    if !changed {
        return;
    }
    if let Some(p) = &phone {
        if let Err(e) = shared::write_phone_addr(p.addr) {
            shared::log("app", &format!("Kunne ikke skrive phone.txt: {e}"));
        }
        shared::log("app", &format!("Fant mobil: {} på {}", p.name, p.addr));
    }
    *CURRENT.lock().unwrap() = phone;
    on_change();
}

/// Kalles av kabel-delen når en mobil kobles til (Some) eller fra (None).
pub fn set_usb(phone: Option<Phone>, on_change: &impl Fn()) {
    *USB.lock().unwrap() = phone.clone();
    match phone {
        Some(p) => set_current(Some(p), on_change),
        None => {
            let wifi = WIFI.lock().unwrap().clone();
            set_current(wifi, on_change);
        }
    }
}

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
    // (Ikke en gammel kabeladresse: er kabelen i, finner kabel-delen den selv.)
    if let Some(addr) = shared::read_phone_addr().filter(|a| !a.ip().is_loopback()) {
        *CURRENT.lock().unwrap() = Some(Phone { name: "Mobil".into(), addr });
        on_change();
    }
    loop {
        let mut phones = scan(Duration::from_secs(3));
        // mDNS-svar blokkeres ofte av brannmuren når nettet er «Offentlig».
        // Da leter vi selv: utgående TCP til mobilens port på hele det lokale nettet.
        if phones.is_empty() && CURRENT.lock().unwrap().is_none() {
            phones = scan_subnet();
        }
        if let Some(phone) = choose(&phones) {
            *WIFI.lock().unwrap() = Some(phone.clone());
            // Kabel går foran Wi-Fi.
            if USB.lock().unwrap().is_none() {
                set_current(Some(phone), &on_change);
            }
        }
        let known = CURRENT.lock().unwrap().is_some();
        std::thread::sleep(Duration::from_secs(if known { 60 } else { 10 }));
    }
}

/// Finnes flere mobiler, beholdes den vi brukte sist (fase 1 har ikke valg i menyen ennå).
fn choose(phones: &[Phone]) -> Option<Phone> {
    let current = WIFI.lock().unwrap().clone().or_else(|| CURRENT.lock().unwrap().clone());
    if let Some(c) = &current {
        if let Some(p) = phones.iter().find(|p| p.name == c.name || p.addr.ip() == c.addr.ip()) {
            return Some(p.clone());
        }
    }
    phones.first().cloned()
}

/// IPv4-adressen PC-en bruker ut på nettet (sender ingen pakker).
fn local_ipv4() -> Option<Ipv4Addr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:9").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// Alle PC-ens egne IPv4-nett (adresse + nettmaske-lengde), uten loopback og 169.254.
fn local_networks() -> Vec<(Ipv4Addr, u8)> {
    use windows::Win32::NetworkManagement::IpHelper::*;
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    let mut out = Vec::new();
    unsafe {
        let mut size: u32 = 32 * 1024;
        let mut buf = vec![0u8; size as usize];
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut ret = GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(buf.as_mut_ptr() as *mut _), &mut size);
        if ret == 111 {
            buf = vec![0u8; size as usize];
            ret = GetAdaptersAddresses(AF_INET.0 as u32, flags, None, Some(buf.as_mut_ptr() as *mut _), &mut size);
        }
        if ret != 0 {
            return out;
        }
        let mut a = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !a.is_null() {
            let mut u = (*a).FirstUnicastAddress;
            while !u.is_null() {
                let sa = (*u).Address.lpSockaddr;
                if !sa.is_null() && (*sa).sa_family == AF_INET {
                    let sin = &*(sa as *const SOCKADDR_IN);
                    let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.S_un.S_addr));
                    if !ip.is_loopback() && !ip.is_link_local() {
                        out.push((ip, (*u).OnLinkPrefixLength));
                    }
                }
                u = (*u).Next;
            }
            a = (*a).Next;
        }
    }
    if out.is_empty() {
        if let Some(ip) = local_ipv4() {
            out.push((ip, 24));
        }
    }
    out
}

/// Prøver alle adressene i hvert av PC-ens lokale nett (kablet, Wi-Fi, hotspot)
/// på mobilens kontrollport. Godtar bare noe som svarer med Mobilkamera-HELLO.
fn scan_subnet() -> Vec<Phone> {
    let mut all = Vec::new();
    for (me, prefix) in local_networks() {
        all.extend(scan_one(me, prefix));
    }
    all
}

fn scan_one(me: Ipv4Addr, prefix: u8) -> Vec<Phone> {
    let prefix = prefix.clamp(20, 30) as u32;
    let mask = u32::MAX << (32 - prefix);
    let me_n = u32::from(me);
    let net = me_n & mask;
    let bcast = net | !mask;
    let found = std::sync::Arc::new(Mutex::new(Vec::new()));
    let hosts: Vec<Ipv4Addr> = (net + 1..bcast).filter(|&h| h != me_n).map(Ipv4Addr::from).collect();
    let per_thread = hosts.len().div_ceil(128).max(1);
    let handles: Vec<_> = hosts
        .chunks(per_thread)
        .map(|chunk| {
            let chunk = chunk.to_vec();
            let found = found.clone();
            std::thread::spawn(move || {
                for ip in chunk {
                    let addr = SocketAddr::V4(SocketAddrV4::new(ip, shared::CONTROL_PORT));
                    let Ok(s) = std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(300)) else { continue };
                    let _ = s.set_read_timeout(Some(Duration::from_millis(1500)));
                    let mut s = s;
                    if let Ok(m) = shared::read_message(&mut s) {
                        if m.kind == shared::msg::HELLO {
                            let hello = String::from_utf8_lossy(&m.payload).into_owned();
                            let name = hello
                                .split("\"name\":\"")
                                .nth(1)
                                .and_then(|r| r.split('"').next())
                                .unwrap_or("Mobil")
                                .to_string();
                            found.lock().unwrap().push(Phone { name, addr });
                        }
                    }
                }
            })
        })
        .collect();
    for h in handles {
        let _ = h.join();
    }
    let v = found.lock().unwrap().clone();
    shared::log("app", &format!("Nettsøk på {}/{prefix}: fant {} mobil(er)", Ipv4Addr::from(net), v.len()));
    v
}
