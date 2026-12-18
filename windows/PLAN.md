# Windows-appen

**Språk:** Rust (`windows-rs`), alternativt C++. **Krav:** Windows 11 (Windows 10 kommer i fase 6).

## To deler

### 1. Virtuelt kamera (`mobilkamera_source.dll`)
- En COM-DLL som implementerer en Media Foundation **media source** (`IMFMediaSource`, `IMFMediaStream`).
- Registreres med `MFCreateVirtualCamera` og vises i alle apper som «Mobilkamera».
- Windows Frame Server laster DLL-en **først når en app åpner kameraet**, og det er dette som gir av/på automatisk.
- Formater som tilbys: NV12 1920×1080 @30/60, 1280×720 @30/60.
- Ved `Start` får tray-appen beskjed og sender `START` til mobilen. Ved `Stop` sender den `STOP`.

### 2. Tray-app (`mobilkamera.exe`)
- Ikon i systemstatusfeltet. Menyen har: profiler (Spill, Høy kvalitet …), oppløsning, FPS, bitrate, kodek, kamera, og et lite innstillingsvindu for zoom, fokus, eksponering og hvitbalanse (se [innstillinger.md](../docs/innstillinger.md)). Vinduet lukkes helt når du lukker det, så det ikke bruker minne.
- Valgfrie hurtigtaster for å bytte profil uten å gå ut av spillet (`RegisterHotKey`).
- **Trådløst først:** Finner mobilen med mDNS (`DnsServiceBrowse` i Windows), viser QR-kode for paring første gang, og kobler til automatisk etterpå. Mottar video over UDP med FEC og sender `STATS` tilbake for automatisk bitrate.
- USB (adb forward) er et valg i menyen.
- **Dekoder på GPU:** Media Foundation H.264/HEVC-dekoder med `IMFDXGIDeviceManager` (D3D11). Ut kommer NV12-teksturer.
- Bildet deles med kamera-DLL-en som en **delt D3D11-tekstur** (`IDXGIResource1::CreateSharedHandle`), så bildet aldri går via prosessorminnet.
- Faller tilbake til CPU-kopi bare hvis GPU-deling ikke virker.

## Viktig for spillytelse
- Lav prioritet: `SetPriorityClass(BELOW_NORMAL_PRIORITY_CLASS)` og D3D11-enheten med lav GPU-prioritet.
- Ingen tråd som spinner: alt er hendelsesstyrt (socket-hendelser, MF-callbacks).
- Når kameraet ikke er i bruk: ingen dekoder lastet, bare én sovende socket.
- Bundlet `adb.exe` startes bare hvis du velger USB.
- Første gang trådløs tilkobling brukes, må Windows-brannmuren tillate appen på private nett. Installasjonsprogrammet legger inn regelen.

## Måltall
| | Ingen app bruker kamera | 1080p30 i bruk |
|---|---|---|
| RAM | < 10 MB | < 30 MB |
| CPU | 0 % | < 1 % |

## Oppgaver
1. [ ] Tray-app som finner mobilen med mDNS, kobler til trådløst og skriver strømmen til fil
2. [ ] GPU-dekoding til NV12-tekstur, vis i et testvindu
3. [ ] Media source-DLL med testmønster, registrer med `MFCreateVirtualCamera`
4. [ ] Koble dekoder → DLL (delt tekstur)
5. [ ] Av/på-signal fra DLL → tray-app → mobil
6. [ ] Test i Discord, Teams, Chrome og OBS
7. [ ] Måling med PresentMon mens et spill kjører
8. [ ] Innstillingsmeny og profiler, endring under samtale
9. [ ] QR-paring, kryptering, UDP + FEC, automatisk bitrate
10. [ ] Hurtigtaster
11. [ ] Installasjonsprogram (MSIX eller Inno Setup), brannmurregel, autostart
