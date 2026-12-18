//! Auto-oppdatering for Windows.
//!
//! 1. Henter latest.json (samme fil som Android bruker) hver 6. time.
//! 2. Er det en nyere versjon, lastes filene ned og sjekkes:
//!    SHA-256 for hver fil + Ed25519-signatur laget med din private nøkkel.
//!    Uten gyldig signatur blir ingenting installert.
//! 3. Venter til ingen app bruker kameraet.
//! 4. Bytter filene i `C:\ProgramData\Mobilkamera\app` (kjørende filer kan
//!    døpes om i Windows, så de flyttes til side) og starter appen på nytt.

use crate::http;
use ed25519_dalek::{Signature, VerifyingKey};
use mobilkamera_shared as shared;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Settes når du bygger: `MOBILKAMERA_UPDATE_URL=https://…/latest.json cargo build --release`.
const UPDATE_URL: Option<&str> = option_env!("MOBILKAMERA_UPDATE_URL");
/// Offentlig nøkkel som oppdateringer må være signert med (release-keys/public.hex).
const PUBLIC_KEY_HEX: &str = include_str!("../../release-keys/public.hex");
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Bare disse filene kan oppdateres.
const ALLOWED_FILES: &[&str] = &[
    "mobilkamera.exe",
    "mobilkamera_vcam.dll",
    // Googles adb, for kabel.
    "adb.exe",
    "AdbWinApi.dll",
    "AdbWinUsbApi.dll",
];

pub fn enabled() -> bool {
    UPDATE_URL.is_some_and(|u| u.starts_with("https://"))
}

struct FileEntry {
    name: String,
    url: String,
    sha256: String,
}

struct Release {
    version: String,
    files: Vec<FileEntry>,
    signature: String,
}

/// Kjører for alltid i en egen tråd.
pub fn run(status: impl Fn(String)) {
    cleanup_old_files();
    if !enabled() {
        return;
    }
    std::thread::sleep(Duration::from_secs(30)); // ikke forstyrr oppstarten
    loop {
        match check_and_install(&status) {
            Ok(true) => restart(),
            Ok(false) => {}
            Err(e) => shared::log("app", &format!("Oppdatering: {e}")),
        }
        std::thread::sleep(Duration::from_secs(6 * 60 * 60));
    }
}

/// Returnerer `Ok(true)` når nye filer er på plass og appen bør starte på nytt.
pub fn check_and_install(status: &impl Fn(String)) -> Result<bool, String> {
    let url = UPDATE_URL.ok_or("ingen oppdaterings-URL")?;
    let json = String::from_utf8(http::get(url, 256 * 1024)?).map_err(|_| "latest.json er ikke tekst")?;
    let release = parse_release(&json).ok_or("fant ikke «windows» i latest.json")?;
    if !shared::version_newer(&release.version, CURRENT_VERSION) {
        return Ok(false);
    }
    status(format!("Laster ned versjon {} …", release.version));

    // Sjekk signaturen før vi i det hele tatt laster ned filene.
    verify_signature(&release)?;

    let dir = shared::app_dir();
    let mut downloaded = Vec::new();
    for f in &release.files {
        // Hopp over filer som allerede er like (adb endres sjelden).
        if let Ok(local) = std::fs::read(dir.join(&f.name)) {
            let h: String = Sha256::digest(&local).iter().map(|b| format!("{b:02x}")).collect();
            if h == f.sha256 {
                continue;
            }
        }
        let data = http::get(&f.url, 50 * 1024 * 1024)?;
        let hash: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
        if hash != f.sha256 {
            return Err(format!("{} har feil sjekksum", f.name));
        }
        let tmp = dir.join(format!("{}.new", f.name));
        std::fs::write(&tmp, &data).map_err(|e| format!("skriv {}: {e}", tmp.display()))?;
        downloaded.push((tmp, dir.join(&f.name)));
    }

    // Ikke bytt midt i en samtale.
    while shared::in_use_file().exists() {
        status(format!("Versjon {} er klar, installeres når kameraet ikke er i bruk", release.version));
        std::thread::sleep(Duration::from_secs(30));
    }

    if downloaded.iter().any(|(_, t)| t.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Adb") || n == "adb.exe")) {
        crate::usb::shutdown();
    }
    for (new, target) in &downloaded {
        replace_file(new, target)?;
    }
    if downloaded.iter().any(|(_, t)| t.ends_with("mobilkamera_vcam.dll")) {
        // Kameratjenesten har den gamle DLL-en lastet. En kopi med versjonsnavn
        // og en peker gjør at den sender videre til den nye neste gang kameraet åpnes.
        let versioned = format!("mobilkamera_vcam-{}.dll", release.version);
        std::fs::copy(dir.join("mobilkamera_vcam.dll"), dir.join(&versioned))
            .map_err(|e| format!("kopier {versioned}: {e}"))?;
        let tmp = dir.join("vcam-current.txt.new");
        std::fs::write(&tmp, &versioned).map_err(|e| format!("skriv peker: {e}"))?;
        replace_file(&tmp, &dir.join("vcam-current.txt"))?;
    }
    shared::log("app", &format!("Oppdatert til {}", release.version));
    Ok(true)
}

fn verify_signature(r: &Release) -> Result<(), String> {
    let key_bytes: [u8; 32] = unhex(PUBLIC_KEY_HEX).try_into().map_err(|_| "ugyldig offentlig nøkkel")?;
    let key = VerifyingKey::from_bytes(&key_bytes).map_err(|_| "ugyldig offentlig nøkkel")?;
    let sig_bytes: [u8; 64] = unhex(&r.signature).try_into().map_err(|_| "ugyldig signatur")?;
    let sig = Signature::from_bytes(&sig_bytes);
    let mut msg = format!("mobilkamera-windows\n{}\n", r.version);
    for f in &r.files {
        msg.push_str(&format!("{}:{}\n", f.name, f.sha256));
    }
    key.verify_strict(msg.as_bytes(), &sig).map_err(|_| "signaturen stemmer ikke, oppdateringen er avvist".to_string())
}

/// Windows lar deg døpe om en fil som er i bruk (exe-en vår, eller DLL-en som Frame Server
/// har lastet), men ikke overskrive den. Derfor: gammel → .old-N, ny → riktig navn.
fn replace_file(new: &Path, target: &Path) -> Result<(), String> {
    if target.exists() {
        let mut n = 0;
        let old = loop {
            let candidate = target.with_extension(format!("old-{n}"));
            if !candidate.exists() || std::fs::remove_file(&candidate).is_ok() {
                break candidate;
            }
            n += 1;
        };
        std::fs::rename(target, &old).map_err(|e| format!("flytt {}: {e}", target.display()))?;
    }
    std::fs::rename(new, target).map_err(|e| format!("installer {}: {e}", target.display()))
}

/// Rydder bort gamle versjoner som ikke lenger er i bruk.
fn cleanup_old_files() {
    let current = std::fs::read_to_string(shared::app_dir().join("vcam-current.txt")).ok().map(|s| s.trim().to_string());
    if let Ok(entries) = std::fs::read_dir(shared::app_dir()) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.contains(".old-") || name.ends_with(".new") {
                let _ = std::fs::remove_file(e.path());
            }
            // Gamle versjonerte kamera-DLL-er (feiler stille hvis kameratjenesten fortsatt har dem lastet).
            if name.starts_with("mobilkamera_vcam-") && name.ends_with(".dll") && Some(name.as_str()) != current.as_deref() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn restart() -> ! {
    let exe: PathBuf = shared::app_dir().join("mobilkamera.exe");
    let _ = std::process::Command::new(exe).arg("--etter-oppdatering").spawn();
    std::process::exit(0);
}

fn unhex(s: &str) -> Vec<u8> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return Vec::new();
    }
    (0..s.len()).step_by(2).filter_map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

// ---------- Liten JSON-leser for akkurat vårt format ----------
// latest.json lages av release-skriptet, så formatet er kjent. Vi unngår et helt JSON-bibliotek.

fn parse_release(json: &str) -> Option<Release> {
    let win = &json[json.find("\"windows\"")?..];
    let version = string_field(win, "version")?;
    let signature = string_field(win, "signature")?;
    let files_start = win.find("\"files\"")?;
    let files_part = &win[files_start..];
    let end = files_part.find(']')?;
    let mut files = Vec::new();
    for obj in files_part[..end].split('{').skip(1) {
        let name = string_field(obj, "name")?;
        if !ALLOWED_FILES.contains(&name.as_str()) {
            return None;
        }
        files.push(FileEntry { name, url: string_field(obj, "url")?, sha256: string_field(obj, "sha256")?.to_lowercase() });
    }
    if files.is_empty() {
        return None;
    }
    Some(Release { version, files, signature })
}

fn string_field(s: &str, key: &str) -> Option<String> {
    let k = format!("\"{key}\"");
    let after = &s[s.find(&k)? + k.len()..];
    let after = after.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    Some(after[..after.find('"')?].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest() {
        let j = r#"{"android":{"versionCode":3},"windows":{"version":"0.3.0","files":[{"name":"mobilkamera.exe","url":"https://x/mobilkamera.exe","sha256":"AB"}],"signature":"00"}}"#;
        let r = parse_release(j).unwrap();
        assert_eq!(r.version, "0.3.0");
        assert_eq!(r.files[0].sha256, "ab");
    }

    #[test]
    fn rejects_unknown_files() {
        let j = r#"{"windows":{"version":"1","files":[{"name":"evil.exe","url":"https://x","sha256":"00"}],"signature":"00"}}"#;
        assert!(parse_release(j).is_none());
    }
}
