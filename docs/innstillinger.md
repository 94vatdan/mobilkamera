# Innstillinger: kvalitet og bilde

Alt kan endres **både fra mobilen og fra PC-/Mac-ikonet**, og endringene vises begge steder. Det meste virker mens du er i en samtale, uten at kameraet kobles fra.

## Ferdige profiler (ett klikk)

| Profil | Oppløsning | FPS | Bitrate | Bruk |
|---|---|---|---|---|
| **Spill** (standard) | 1080p | 30 | 8 Mbit/s | Mens du spiller, lavest belastning |
| **Høy kvalitet** | 1080p | 60 | 16 Mbit/s | Når du ikke spiller, eller i OBS |
| **Maks** | 1440p / 4K* | 30 | 25–40 Mbit/s | Opptak i OBS |
| **Svakt nett** | 720p | 30 | 3 Mbit/s | Dårlig Wi-Fi |
| **Egendefinert** | – | – | – | Dine egne valg lagres som profil |

*Discord, Teams og Zoom sender sjelden mer enn 720p–1080p ut til andre. Mer enn 1080p hjelper derfor bare i OBS og ved opptak.

## Alle innstillinger

### Video
| Innstilling | Valg | Kan endres under samtale? |
|---|---|---|
| Oppløsning | 720p, 1080p, 1440p, 4K (det mobilen klarer) | Ja, gir et kort hakk (~0,5 s) |
| Bildefrekvens | 24, 30, 60 | Ja, kort hakk |
| Bitrate | Auto (tilpasser seg nettet) eller fast 2–40 Mbit/s | Ja, sømløst |
| Kodek | H.264 (virker overalt) eller HEVC (bedre bilde på samme bitrate) | Ja, kort hakk |

### Kamera
| Innstilling | Valg |
|---|---|
| Kamera | Bak, front, vidvinkel, tele (det mobilen har) |
| Zoom | Glidebryter, digitalt og optisk |
| Fokus | Auto, lås fokus, manuell avstand |
| Eksponering | Auto, lås, lysere/mørkere (± EV) |
| Hvitbalanse | Auto, lås, varm/kald, eller fast Kelvin |
| ISO og lukkertid | Auto eller manuell (for viderekomne) |
| Lommelykt | Av/på |

### Bilde
| Innstilling | Valg |
|---|---|
| Speilvending | Av/på (bare forhåndsvisningen, eller det andre ser) |
| Rotasjon | 0°, 90°, 180°, 270° (mobilen liggende eller stående) |
| Beskjæring | Velg utsnitt, f.eks. stående mobil til 16:9 |

### Mobil
| Innstilling | Valg |
|---|---|
| Skjerm av mens den strømmer | Av/på |
| Temperaturvern | Senk kvaliteten automatisk når mobilen blir varm |
| Hold Wi-Fi våken | Av/på (hindrer at strømsparing på mobilen gir hakking) |

## Slik henger det sammen
- Mobilen sender liste over hva kameraet og koderen klarer (`HELLO`). Menyene viser bare det som faktisk virker på din mobil.
- **Bitrate, zoom, fokus, eksponering, hvitbalanse og lommelykt** endres direkte, uten avbrudd.
- **Oppløsning, FPS og kodek** krever at koderen startes på nytt. Mobilen sender et nytt nøkkelbilde, og det virtuelle kameraet fortsetter med samme bildestørrelse ut mot Discord. Bildet blir skalert på GPU-en hvis det trengs, så samtalen ikke faller ut.
- Innstillingene lagres på mobilen. Neste gang bruker den det du hadde sist.
- Hurtigtast på PC (valgfritt): bytt profil uten å gå ut av spillet.
