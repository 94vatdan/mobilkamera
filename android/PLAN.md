# Android-appen

**Språk:** Kotlin. **Min. versjon:** Android 8 (API 26), testet på Android 14 og 15.

## Oppbygning
- **MainActivity:** Forhåndsvisning, valg av kamera og kvalitet, og status (tilkoblet / strømmer / venter).
- **StreamService:** En forgrunnstjeneste med varsel, slik at strømmingen fortsetter når skjermen er av eller appen ligger i bakgrunnen.
- **CameraPipeline:** Camera2. Kameraet skriver direkte til `MediaCodec.createInputSurface()`, så bildet aldri kopieres i Java/Kotlin.
- **Encoder:** MediaCodec H.264 (alltid) og HEVC (hvis mobilen støtter det).
  - `KEY_BITRATE_MODE = CBR`, bitrate 8–16 Mbit/s
  - `KEY_I_FRAME_INTERVAL = 2`
  - lav forsinkelse: `KEY_LATENCY = 0` og `KEY_PRIORITY = 0` der det støttes, ingen B-bilder
  - `PARAMETER_KEY_REQUEST_SYNC_FRAME` når PC-en ber om nøkkelbilde
- **Server:** Kontroll over TCP 27183 og video over UDP/TCP 27184 (se [protokollen](../docs/protokoll.md)). mDNS-annonsering med `NsdManager`.
- **Trådløst:** QR-skanner for paring (CameraX + ML Kit, eller ZXing), `WifiManager.WifiLock` (lav forsinkelse-modus) så mobilen ikke sparer strøm på Wi-Fi under strømming, og automatisk bitrate ut fra `STATS` fra PC-en.
- **Innstillinger-skjerm:** Profiler og alle valg fra [innstillinger.md](../docs/innstillinger.md). Menyene fylles ut fra `CameraCharacteristics`, så bare det mobilen støtter vises. Lagres med DataStore.

## Kvalitetsgrep
- Bruk **bakkameraet** som standard. Det er mye bedre enn frontkameraet.
- Lås eksponering og hvitbalanse når bildet er bra, så det ikke «pumper».
- `CONTROL_VIDEO_STABILIZATION_MODE` av. Stabilisering gir forsinkelse og beskjæring, og mobilen står i et stativ.
- Fast fps-område (`CONTROL_AE_TARGET_FPS_RANGE` = [30,30] eller [60,60]).
- Riktig fargeområde (BT.709, begrenset område) settes i koderen, så fargene stemmer på PC-en.

## Batteri og varme
- Kamera og koder er helt av til PC-en sender `START`.
- Knapp for «skjerm av»: dimmer forhåndsvisningen til svart, og strømmen går videre.
- Vis temperaturvarsel (`PowerManager.getCurrentThermalStatus`) og senk automatisk til 30 fps ved overoppheting.

## Tillatelser
`CAMERA`, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_CAMERA`, `INTERNET`, `POST_NOTIFICATIONS`, (senere `RECORD_AUDIO`).

## Oppgaver
1. [ ] Nytt prosjekt, Camera2-forhåndsvisning
2. [ ] Kamera → MediaCodec → fil (sjekk at H.264 er gyldig)
3. [ ] TCP-server og protokoll
4. [ ] Test trådløst: `ffplay tcp://<mobil-ip>:27184`
5. [ ] Forgrunnstjeneste, START/STOP, WifiLock
6. [ ] mDNS-annonsering
7. [ ] Innstillinger-skjerm og profiler, endring under strømming (`SET`)
8. [ ] QR-paring og kryptering
9. [ ] UDP + FEC og automatisk bitrate
10. [ ] Skjerm av og temperaturvern
11. [ ] USB via `adb forward` som valg
