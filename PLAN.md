# Mobilkamera – bruk mobilen som webkamera

**Mål:** Android-mobilen blir et webkamera i Windows og macOS (Discord, Teams, Zoom, OBS, nettleser).
Bildet skal være skarpt, og spillet ditt skal ikke merke noe til det.

## Krav

| Krav | Mål |
|---|---|
| RAM på PC/Mac | under 30 MB mens den kjører, nesten ingenting når ingen bruker kameraet |
| CPU på PC/Mac | under 1 % av én kjerne ved 1080p30 |
| GPU | Bare videodekoderen (NVDEC / Quick Sync / AMD VCN / Apple Media Engine). Den sitter ved siden av 3D-kjernene og stjeler ikke FPS fra spillet. |
| Kvalitet | 1080p30 som standard, 1080p60 som valg, 8–16 Mbit/s H.264 eller HEVC |
| Forsinkelse | under 150 ms trådløst, under 100 ms via USB |
| Tilkobling | **Trådløst (Wi-Fi) er hovedtilkoblingen**, og USB er et valg |
| Innstillinger | Oppløsning, FPS, bitrate, kodek, kamera, zoom, fokus, eksponering m.m. kan endres fra mobilen og fra PC-ikonet, også under en samtale. Se [docs/innstillinger.md](docs/innstillinger.md) |

## Prinsippet som gjør det lett

Mobilen gjør den tunge jobben, og datamaskinen bare sender bildet videre.

```
[Mobil]                                   [PC / Mac]
Kamera ─► maskinvare-koder ─► nettverk ─► maskinvare-dekoder ─► virtuelt kamera ─► Discord osv.
         (H.264/HEVC,         (USB eller   (GPU-ens videoblokk,   (NV12-bilder,
          null kopiering)      Wi-Fi)       null kopiering)        ingen fargekonvertering)
```

1. **Mobilen koder** med maskinvarekoderen (MediaCodec). Kameraet skriver direkte inn i koderen, så bildet kopieres aldri i minnet på mobilen.
2. **PC-en dekoder med maskinvare**, ikke med prosessoren. Dekoderen gir NV12, og det er det formatet virtuelle kameraer bruker. Dermed trengs ingen fargekonvertering.
3. **Alt er av når ingen ser på.** Det virtuelle kameraet merker når et program åpner det. Først da får mobilen beskjed om å starte. Lukker du samtalen, stopper mobilen, og PC-programmet ligger i ro uten å bruke prosessor.
4. **Ingen tunge rammeverk.** Ikke Electron, ikke Java og ikke .NET på PC-siden. Det er små, native programmer med et ikon i systemstatusfeltet.
5. **Ingen bildebehandling på PC-en.** Uskarp bakgrunn, filtre og lignende gjøres eventuelt på mobilen eller i Discord/Teams selv.

## De tre appene

| Del | Språk | Viktigste teknologi | Detaljer |
|---|---|---|---|
| Android | Kotlin | Camera2, MediaCodec (surface input), forgrunnstjeneste | [android/PLAN.md](android/PLAN.md) |
| Windows | Rust (windows-rs) eller C++ | Media Foundation Virtual Camera (Win 11), D3D11-dekoding | [windows/PLAN.md](windows/PLAN.md) |
| macOS | Swift | CoreMediaIO Camera Extension, VideoToolbox | [mac/PLAN.md](mac/PLAN.md) |

Felles protokoll mellom mobil og PC: [docs/protokoll.md](docs/protokoll.md)

## Tilkobling

### Trådløst (hovedtilkobling)
- **Første gang:** PC-ikonet viser en QR-kode. Du skanner den med appen, og mobil og PC er paret. Det lagres en felles nøkkel, så ingen andre på nettet kan koble til kameraet ditt.
- **Etterpå:** Mobilen annonserer seg med mDNS (`_mobilkamera._tcp`), og PC-en kobler til automatisk når begge er på samme nett. Du åpner bare appen på mobilen.
- **Transport:** Video går over **UDP (RTP-lignende) med feilretting (FEC)**. En tapt pakke gir da ikke frys og forsinkelse slik TCP gjør. Innstillinger og kommandoer går over en egen liten TCP-forbindelse.
- **Tilpasser seg nettet:** I «Auto»-bitrate måler PC-en pakketap og forsinkelse og ber mobilen gå ned eller opp i bitrate. Bildet blir litt mykere i stedet for å fryse.
- **Kryptert:** Strømmen krypteres med AES-GCM (maskinvarestøttet på både mobil og PC, så det koster nesten ingenting).
- **Gjenoppkobling:** Faller Wi-Fi ut, kobler den seg til igjen av seg selv. Det virtuelle kameraet viser siste bilde i mellomtiden, så Discord ikke mister kameraet.
- **Tips for best trådløs kvalitet:** Mobilen på 5 GHz- eller 6 GHz-nett, PC-en gjerne med kabel til ruteren, og mobilen i nærheten av ruteren. 1080p30 på 8 Mbit/s er lett for et vanlig hjemmenett.
- **Ingen ruter?** Senere: mobilen kan lage sitt eget hotspot (Wi-Fi Direct) som PC-en kobler seg til.

### USB (valg)
- For deg som vil ha null risiko for hakking og vil lade samtidig. Bruker `adb forward` (krever USB-feilsøking), og senere USB-tethering, så adb ikke trengs.
- Samme protokoll som trådløst, bare med en annen vei.

## Faser

| Fase | Innhold | Ferdig når |
|---|---|---|
| **0. Bevis** | Android-appen sender H.264 **over Wi-Fi**. PC-en spiller strømmen med `ffplay`. | Du ser bildet trådløst på PC-en med under 150 ms forsinkelse |
| **1. Windows MVP** | Virtuelt kamera på Windows 11, trådløst med mDNS, fast 1080p30 | Kameraet dukker opp i Discord og brukes i en samtale mens du spiller, uten kabel |
| **2. Lavt forbruk** | Av/på når kameraet åpnes og lukkes, dekoding helt på GPU, måling | Kravtabellen over er målt og oppfylt |
| **3. Innstillinger** | Profiler og alle valg i [innstillinger.md](docs/innstillinger.md), både i mobilappen og i PC-menyen, endres under samtale | Du kan bytte kvalitet midt i en Discord-samtale uten at den faller ut |
| **4. Stabil trådløs** | UDP + feilretting, automatisk bitrate, QR-paring, kryptering, gjenoppkobling | 30 min trådløs samtale uten frys, også når noen andre strømmer på nettet |
| **5. macOS** | Camera Extension og VideoToolbox | Kameraet virker i FaceTime, Zoom og Discord |
| **6. Finpuss** | USB som valg, hurtigtaster, installasjonspakker | Installer, skann QR, og så virker det |
| **7. (Valgfritt)** | Mobilen som mikrofon, Windows 10 (DirectShow), Wi-Fi Direct uten ruter | – |

## Måling av «nesten null»

- Windows: Oppgavebehandling (CPU, minne, GPU «Video Decode») og PresentMon for spill-FPS med og uten kamera.
- Mac: Aktivitetsmonitor og `powermetrics`.
- Test: et krevende spill med fast FPS, 10 minutter uten kamera, så 10 minutter med Discord-video. FPS og frametime skal være like.

## Risikoer og åpne spørsmål

- **macOS-signering:** Camera Extension er en systemutvidelse. For å kjøre den normalt trengs et betalt Apple Developer-medlemskap (99 USD i året). Uten det må SIP slås av under utvikling.
- **Windows 10:** Virtual Camera-API-et finnes bare i Windows 11. Windows 10 krever en DirectShow-løsning, som er tregere og ikke virker i alle programmer.
- **Varme på mobilen:** Lang 1080p60-strømming kan gjøre mobilen varm. Skjerm av, lading og 30 fps hjelper.
- **Ferdige alternativer finnes:** DroidCam og Iriun gjør noe lignende. Hvis du vil teste konseptet før du bygger, kan du prøve en av dem først. Fordelen med egen app er full kontroll over forbruk og kvalitet.

## Mappestruktur

```
mobilkamera/
├── PLAN.md            ← denne filen
├── docs/protokoll.md  ← format på strømmen mellom mobil og PC
├── docs/innstillinger.md ← alle kvalitets- og kamerainnstillinger
├── android/           ← Kotlin-app
├── windows/           ← tray-app + virtuelt kamera (DLL)
└── mac/               ← menylinje-app + Camera Extension
```
