//! Mobilkamera – tray-appen for Windows 11.
//!
//! - Registrerer det virtuelle kameraet «Mobilkamera» så lenge appen kjører.
//! - Finner mobilen på Wi-Fi (mDNS) og forteller kamera-DLL-en hvor den er.
//! - Oppdaterer seg selv.
//! Appen gjør ingenting tungt selv: video går rett fra mobilen til kamera-DLL-en,
//! og bare når en app faktisk bruker kameraet.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("Mobilkamera for Windows må bygges for Windows.");
}

#[cfg(windows)]
mod discovery;
#[cfg(windows)]
mod http;
#[cfg(windows)]
mod updater;
#[cfg(windows)]
mod usb;

#[cfg(windows)]
fn main() {
    win::main();
}

#[cfg(windows)]
mod win {
    use crate::{discovery, updater, usb};
    use mobilkamera_shared as shared;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::time::Duration;
    use windows::Win32::Foundation::*;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{CreateMutexW, SetPriorityClass, GetCurrentProcess, BELOW_NORMAL_PRIORITY_CLASS};
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{HSTRING, PCWSTR, w};

    const WM_TRAY: u32 = WM_APP + 1;
    const WM_REFRESH: u32 = WM_APP + 2;
    const ID_STATUS: usize = 1;
    const ID_UPDATE: usize = 2;
    const ID_LOGS: usize = 3;
    const ID_QUIT: usize = 4;

    static HWND_MAIN: AtomicIsize = AtomicIsize::new(0);
    static TRAY_ICON: AtomicIsize = AtomicIsize::new(0);

    /// Logoen (assets/logo-32.png) bakt inn i programmet.
    const LOGO_PNG: &[u8] = include_bytes!("../../../assets/logo-32.png");

    fn tray_icon() -> HICON {
        let cached = TRAY_ICON.load(Ordering::SeqCst);
        if cached != 0 {
            return HICON(cached as *mut _);
        }
        // Windows kan lage et ikon rett fra PNG-data.
        let icon = unsafe {
            CreateIconFromResourceEx(LOGO_PNG, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR)
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))
                .unwrap_or_default()
        };
        TRAY_ICON.store(icon.0 as isize, Ordering::SeqCst);
        icon
    }
    static UPDATE_STATUS: Mutex<String> = Mutex::new(String::new());

    pub fn main() {
        unsafe {
            // Lav prioritet: spillet ditt skal alltid gå først.
            let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        if !single_instance() {
            return;
        }
        let _ = std::fs::create_dir_all(shared::data_dir());
        shared::log("app", &format!("Starter Mobilkamera {}", env!("CARGO_PKG_VERSION")));

        // Det virtuelle kameraet finnes så lenge `_camera` lever (resten av programmet).
        // Feiler kameraet, fortsetter appen likevel, slik at den kan hente en rettet versjon.
        let _camera = match register_camera() {
            Ok(c) => Some(c),
            Err(e) => {
                shared::log("app", &format!("Kunne ikke registrere kameraet: {e}"));
                *UPDATE_STATUS.lock().unwrap() = format!("Kameraet virker ikke ({e}). Venter på oppdatering …");
                std::thread::spawn(move || {
                    message(&format!(
                        "Kunne ikke lage det virtuelle kameraet.\n\n{e}\n\n\
                         Appen ser etter en rettet versjon og oppdaterer seg selv."
                    ))
                });
                None
            }
        };

        std::thread::Builder::new().name("discovery".into()).spawn(|| discovery::run(refresh)).ok();
        std::thread::Builder::new().name("usb".into()).spawn(|| usb::run(refresh)).ok();
        std::thread::Builder::new()
            .name("updater".into())
            .spawn(|| {
                updater::run(|s| {
                    *UPDATE_STATUS.lock().unwrap() = s;
                    refresh();
                })
            })
            .ok();
        // Oppdater statusen jevnlig (kamera i bruk / ikke i bruk).
        std::thread::Builder::new()
            .name("status".into())
            .spawn(|| loop {
                std::thread::sleep(Duration::from_secs(5));
                refresh();
            })
            .ok();

        run_tray();
    }

    fn single_instance() -> bool {
        let after_update = std::env::args().any(|a| a == "--etter-oppdatering");
        for _ in 0..(if after_update { 20 } else { 1 }) {
            unsafe {
                let handle = CreateMutexW(None, true, w!("Local\\Mobilkamera"));
                if handle.is_ok() && GetLastError() != ERROR_ALREADY_EXISTS {
                    std::mem::forget(handle); // holdes til programmet avsluttes
                    return true;
                }
                if let Ok(h) = handle {
                    let _ = CloseHandle(h);
                }
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        false
    }

    struct Camera(IMFVirtualCamera);
    impl Drop for Camera {
        fn drop(&mut self) {
            unsafe {
                let _ = self.0.Shutdown();
            }
        }
    }

    fn register_camera() -> windows::core::Result<Camera> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let cam = MFCreateVirtualCamera(
                MFVirtualCameraType_SoftwareCameraSource,
                MFVirtualCameraLifetime_Session, // forsvinner når appen avsluttes
                MFVirtualCameraAccess_CurrentUser,
                &HSTRING::from(shared::CAMERA_NAME),
                &HSTRING::from(shared::VCAM_CLSID_STR),
                None,
            )?;
            cam.Start(None)?;
            shared::log("app", "Virtuelt kamera registrert");
            Ok(Camera(cam))
        }
    }

    fn status_text() -> String {
        let phone = match discovery::CURRENT.lock().unwrap().as_ref() {
            Some(p) => format!("Mobil: {} ({})", p.name, p.addr.ip()),
            None => "Leter etter mobilen … (åpne appen på mobilen)".to_string(),
        };
        let cam = if shared::in_use_file().exists() { "Kameraet er i bruk" } else { "Kameraet er av" };
        let mut lines = vec![phone, cam.to_string()];
        let cable = usb::STATUS.lock().unwrap().clone();
        if !cable.is_empty() && !cable.ends_with("tilkoblet") {
            lines.push(cable);
        }
        let upd = UPDATE_STATUS.lock().unwrap().clone();
        if !upd.is_empty() {
            lines.push(upd);
        }
        lines.join("\n")
    }

    /// Kan kalles fra hvilken som helst tråd.
    fn refresh() {
        let h = HWND_MAIN.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_REFRESH, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn message(text: &str) {
        unsafe {
            MessageBoxW(None, &HSTRING::from(text), w!("Mobilkamera"), MB_OK | MB_ICONWARNING);
        }
    }

    fn to_wide_fixed<const N: usize>(s: &str) -> [u16; N] {
        let mut out = [0u16; N];
        for (i, c) in s.encode_utf16().take(N - 1).enumerate() {
            out[i] = c;
        }
        out
    }

    fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            ..Default::default()
        };
        nid.hIcon = tray_icon();
        // Tooltip: maks 127 tegn.
        nid.szTip = to_wide_fixed(&format!("Mobilkamera\n{}", status_text()));
        nid
    }

    fn run_tray() {
        unsafe {
            let instance = GetModuleHandleW(None).unwrap_or_default();
            let class = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance.into(),
                lpszClassName: w!("MobilkameraTray"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let Ok(hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("MobilkameraTray"),
                w!("Mobilkamera"),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(instance.into()),
                None,
            ) else {
                return;
            };
            HWND_MAIN.store(hwnd.0 as isize, Ordering::SeqCst);
            let _ = Shell_NotifyIconW(NIM_ADD, &tray_data(hwnd));

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
        }
    }

    fn show_menu(hwnd: HWND) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            for (i, line) in status_text().lines().enumerate() {
                let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, ID_STATUS + 100 + i, &HSTRING::from(line));
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            if updater::enabled() {
                let _ = AppendMenuW(menu, MF_STRING, ID_UPDATE, w!("Se etter oppdateringer nå"));
            }
            let _ = AppendMenuW(menu, MF_STRING, ID_LOGS, w!("Åpne loggmappen"));
            let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, w!("Avslutt"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), hwnd, None);
            let _ = DestroyMenu(menu);
        }
    }

    extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        unsafe {
            match msg {
                WM_TRAY => {
                    let event = (lparam.0 & 0xffff) as u32;
                    if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
                        show_menu(hwnd);
                    }
                    LRESULT(0)
                }
                WM_REFRESH => {
                    let _ = Shell_NotifyIconW(NIM_MODIFY, &tray_data(hwnd));
                    LRESULT(0)
                }
                WM_COMMAND => {
                    match wparam.0 & 0xffff {
                        ID_UPDATE => {
                            std::thread::spawn(|| {
                                let status = |s: String| {
                                    *UPDATE_STATUS.lock().unwrap() = s;
                                    refresh();
                                };
                                match updater::check_and_install(&status) {
                                    Ok(true) => {
                                        let exe = shared::app_dir().join("mobilkamera.exe");
                                        let _ = std::process::Command::new(exe).arg("--etter-oppdatering").spawn();
                                        std::process::exit(0);
                                    }
                                    Ok(false) => status("Du har nyeste versjon".into()),
                                    Err(e) => status(format!("Oppdatering feilet: {e}")),
                                }
                            });
                        }
                        ID_LOGS => {
                            let _ = std::process::Command::new("explorer.exe").arg(shared::data_dir()).spawn();
                        }
                        ID_QUIT => {
                            usb::shutdown();
                            PostQuitMessage(0)
                        }
                        _ => {}
                    }
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
    }
}
