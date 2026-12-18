# macOS-appen

**Språk:** Swift. **Krav:** macOS 13 eller nyere, Apple Silicon og Intel.

## To deler

### 1. Camera Extension (CoreMediaIO)
- En systemutvidelse (`CMIOExtension`) som vises som «Mobilkamera» i FaceTime, Zoom, Discord, OBS og nettlesere.
- Utvidelsen kjører i sin egen prosess som macOS styrer, og den startes bare når en app bruker kameraet.
- `startStream` / `stopStream` sender beskjed til hovedappen, som igjen sender `START` / `STOP` til mobilen.
- Bilder leveres som `CVPixelBuffer` (NV12, `kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange`) støttet av **IOSurface**. Dermed deles de mellom prosessene uten kopiering.

### 2. Menylinje-app
- Bare et ikon i menylinjen (`LSUIElement`), ingen Dock-ikon.
- Menyen har de samme profilene og innstillingene som på Windows (se [innstillinger.md](../docs/innstillinger.md)), laget i SwiftUI `MenuBarExtra`.
- **Trådløst først:** Finner mobilen med Bonjour (`NWBrowser`), QR-paring første gang, video over UDP (`NWConnection`) med FEC. USB via adb er et valg.
- macOS spør om tillatelse til «lokalt nettverk» første gang. Det må godkjennes for at trådløst skal virke.
- **Dekoder med VideoToolbox** (`VTDecompressionSession`) rett til IOSurface-baserte NV12-buffere. Dekodingen går på Media Engine og ikke på CPU eller GPU-kjernene.
- Sender bufferne til utvidelsen via en `CMIOExtension`-sink-strøm, som er Apples anbefalte måte for app → utvidelse.

## Signering (viktig)
- Systemutvidelser må signeres med **Developer ID** og notariseres. Det krever et betalt Apple Developer-medlemskap (99 USD i året).
- Uten medlemskap kan du bare teste med SIP av og `systemextensionsctl developer on`.
- Brukeren må godkjenne utvidelsen én gang i Systeminnstillinger.

## Oppgaver
1. [ ] Xcode-prosjekt: app + Camera Extension-mal, vis testmønster
2. [ ] Signering og installasjon av utvidelsen
3. [ ] Bonjour + trådløst nettverksmottak + VideoToolbox-dekoding
4. [ ] App → utvidelse via sink-strøm
5. [ ] Av/på-signal til mobilen
6. [ ] Innstillingsmeny og profiler
7. [ ] Test i FaceTime, Zoom og Discord, og mål med Aktivitetsmonitor
8. [ ] Notarisering og DMG
