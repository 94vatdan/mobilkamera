# Mobilkamera – Android (fase 1)

Mobilen sender 1080p30 H.264 trådløst til Windows-appen (port 27183, se protokollen) og annonserer seg på nettet, så PC-en finner den selv.
For testing kan du fortsatt se bildet med `ffplay` (port 27184).
Appen oppdaterer seg selv fra GitHub Releases (se hoved-README).

## Slik tester du

### 1. Installer appen på mobilen
Velg én av måtene:
- **Med kabel:** Slå på USB-feilsøking på mobilen og kjør:
  ```bash
  adb install -r ../mobilkamera-fase0.apk
  ```
- **Uten kabel:** Send `mobilkamera-fase0.apk` (ligger i `mobilkamera`-mappen) til mobilen (Google Drive, e-post e.l.), åpne den og tillat installasjon fra «ukjente kilder».

### 2. Start appen
- Gi tilgang til kameraet.
- Appen viser mobilens IP-adresse og en ferdig kommando. Kameraet er av til PC-en kobler til.
- Mobil og PC må være på **samme Wi-Fi-nett** (helst 5 GHz).

### 3. Se bildet på PC/Mac
Installer ffmpeg (`brew install ffmpeg` på Mac, `winget install ffmpeg` på Windows) og kjør kommandoen appen viser, for eksempel:
```bash
ffplay -fflags nobuffer -flags low_delay -framedrop -f h264 tcp://192.168.1.50:27184
```
Lukker du ffplay-vinduet, slår mobilen av kameraet igjen.

### Hva du bør sjekke
- [ ] Bildet kommer opp i løpet av et par sekunder
- [ ] Forsinkelse: vift med hånden og se hvor fort det kommer. Målet er under 150 ms.
- [ ] Skarpt og jevnt bilde over Wi-Fi
- [ ] Kameraet slås av når ffplay lukkes (forhåndsvisningen på mobilen forsvinner)
- [ ] Du kan koble til igjen

## Bygge selv
Krever Android SDK (platform 36) og JDK 17:
```bash
gradle assembleDebug
```
APK-en havner i `app/build/outputs/apk/debug/app-debug.apk`.

## Kode
| Fil | Hva den gjør |
|---|---|
| `MainActivity.kt` | Skjermen, kameratilgang, IP-visning, Wi-Fi-lås. Starter kamera og koder når PC-en kobler til, og stopper når den kobler fra |
| `CameraSource.kt` | Camera2: bakkamera, 1080p, låst 30 fps, stabilisering av |
| `VideoEncoder.kt` | Maskinvare-H.264, CBR 8 Mbit/s, ingen B-bilder, lav forsinkelse, BT.709-farger |
| `StreamServer.kt` | TCP-server på port 27184, én mottaker om gangen, rå H.264 |

## Kode (nytt i fase 1)
| Fil | Hva den gjør |
|---|---|
| `ControlServer.kt` | Protokollen mot PC-appen: HELLO, START/STOP, KEYFRAME, PING og video med 16-byte hode |
| `Updater.kt` | Auto-oppdatering: henter latest.json, laster ned APK, sjekker SHA-256 og installerer med PackageInstaller |
| `MainActivity.kt` | Kameraet går bare når PC-appen har sendt START eller ffplay er koblet til. mDNS-annonsering (`_mobilkamera._tcp`) |

## Begrensninger
- Ingen innstillinger ennå. Alt står fast på 1080p30, 8 Mbit/s, bakkamera.
- Appen må være åpen på skjermen. Strømming i bakgrunnen (forgrunnstjeneste) kommer senere.
- Ingen kryptering eller paring. Alle på samme nett kan koble til.
- Ikke testet på en ekte mobil ennå. Koden er bygget, men ikke kjørt.
