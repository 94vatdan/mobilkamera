//! Lite verktøy for utgivelser (kjøres på Mac/Linux der du bygger utgivelsen).
//!
//!   mobilkamera-release-tool keygen <mappe>
//!       Lager signeringsnøkkel: <mappe>/secret.hex (hemmelig!) og <mappe>/public.hex.
//!
//!   mobilkamera-release-tool sign <secret.hex> <versjon> <url-base> <fil>...
//!       Skriver «windows»-delen av latest.json: SHA-256 for hver fil og en
//!       Ed25519-signatur over versjon + sjekksummer. Windows-appen godtar bare
//!       oppdateringer med gyldig signatur.

use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::process::exit;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    let s = s.trim();
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("ugyldig hex")).collect()
}

fn sha256_file(path: &Path) -> String {
    let data = std::fs::read(path).unwrap_or_else(|e| panic!("kan ikke lese {}: {e}", path.display()));
    hex(&Sha256::digest(&data))
}

/// Samme tekst må bygges likt i Windows-appen (app/src/updater.rs).
fn signed_message(version: &str, files: &[(String, String)]) -> String {
    let mut m = format!("mobilkamera-windows\n{version}\n");
    for (name, sha) in files {
        m.push_str(&format!("{name}:{sha}\n"));
    }
    m
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("keygen") if args.len() == 3 => {
            let dir = Path::new(&args[2]);
            let secret_path = dir.join("secret.hex");
            if secret_path.exists() {
                eprintln!("{} finnes allerede. Slett den selv hvis du virkelig vil lage ny nøkkel.", secret_path.display());
                exit(1);
            }
            let mut seed = [0u8; 32];
            std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut seed)).expect("/dev/urandom");
            let key = SigningKey::from_bytes(&seed);
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(&secret_path, hex(&key.to_bytes())).unwrap();
            std::fs::write(dir.join("public.hex"), hex(&key.verifying_key().to_bytes())).unwrap();
            println!("Laget {} og public.hex", secret_path.display());
        }
        Some("sign") if args.len() >= 6 => {
            let secret: [u8; 32] = unhex(&std::fs::read_to_string(&args[2]).unwrap()).try_into().expect("32 byte nøkkel");
            let key = SigningKey::from_bytes(&secret);
            let version = &args[3];
            let base = args[4].trim_end_matches('/');
            let files: Vec<(String, String)> = args[5..]
                .iter()
                .map(|p| {
                    let path = Path::new(p);
                    (path.file_name().unwrap().to_string_lossy().into_owned(), sha256_file(path))
                })
                .collect();
            let sig = key.sign(signed_message(version, &files).as_bytes());
            let entries: Vec<String> = files
                .iter()
                .map(|(n, s)| format!("{{\"name\":\"{n}\",\"url\":\"{base}/{n}\",\"sha256\":\"{s}\"}}"))
                .collect();
            println!(
                "{{\"version\":\"{version}\",\"files\":[{}],\"signature\":\"{}\"}}",
                entries.join(","),
                hex(&sig.to_bytes())
            );
        }
        _ => {
            eprintln!("Bruk:\n  keygen <mappe>\n  sign <secret.hex> <versjon> <url-base> <fil>...");
            exit(2);
        }
    }
}
