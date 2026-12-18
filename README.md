<img src="assets/logo-512.png" width="96" alt="Mobilkamera-logo">

# Mobilkamera

Bruk Android-mobilen som webkamera i Windows (og senere Mac), trådløst, med høy kvalitet og nesten ingen belastning på PC-en.

- Planen: [PLAN.md](PLAN.md)
- Android-appen: [android/](android/README.md)
- Windows-appen: [windows/](windows/README.md)
- Protokollen: [docs/protokoll.md](docs/protokoll.md)

## Auto-oppdatering
Begge appene oppdaterer seg selv fra GitHub Releases. Du laster bare ned første versjon for hånd.

| | Hvordan |
|---|---|
| Android | Laster ned nye APK-er i bakgrunnen og installerer dem når kameraet ikke er i bruk. Android sjekker at de er signert med samme nøkkel. Første gang ber Android deg tillate «Installer ukjente apper» og bekrefte. Etter det går det av seg selv (Android 12+). |
| Windows | Tray-appen henter nye filer, sjekker SHA-256 og Ed25519-signatur, venter til kameraet ikke er i bruk, bytter filene og starter på nytt. |

## Innstillinger (Android)
Trykk **⚙ Innstillinger** i appen. Der velger du:
- **Profil:** Spill, Høy kvalitet, Maks, Svakt nett eller Egendefinert.
- **Kamera, oppløsning (720p–4K), bildefrekvens (24/30/60) og bitrate (1–40 Mbit/s).** Menyene viser bare det din mobil klarer.
- **Demp skjermen mens den sender**, og **automatisk oppdatering** av/på.

Bitrate endres uten avbrudd. Kamera, oppløsning og fps gir et kort hakk hvis kameraet er i bruk.

## Første publisering
Kjør én gang i din egen terminal, fra denne mappen. Skriptet pusher koden, legger inn nøklene som hemmeligheter og lager første utgivelse:
```bash
bash tools/publiser-forste-gang.sh
```

## Lage en ny versjon
```bash
git tag v0.3.0
```
```bash
git push origin v0.3.0
```
GitHub Actions ([.github/workflows/release.yml](.github/workflows/release.yml)) bygger da APK-en og Windows-filene, signerer dem, lager `latest.json` og publiserer utgivelsen. Installerte apper henter den automatisk.

## ⚠️ Ta vare på nøklene
Disse filene er hemmelige og ligger ikke i git:
- `android/mobilkamera-release.jks` og `android/keystore.properties`: Android godtar bare oppdateringer signert med denne nøkkelen.
- `windows/release-keys/secret.hex`: Windows-appen godtar bare oppdateringer signert med denne.

**Mister du dem, kan ikke appene oppdatere seg selv lenger**, og alle må installere på nytt for hånd. Ta en sikkerhetskopi, for eksempel i en passordbehandler.

## Kabel (USB)

Plugg mobilen inn i PC-en med kabel, så bruker Mobilkamera kabelen i stedet for Wi-Fi.
Appen åpnes da av seg selv på mobilen. Første gang må du gjøre dette på mobilen:

1. Innstillinger → Om telefonen → trykk 7 ganger på «Delversjon» (Build number).
2. Innstillinger → System → Utvikleralternativer → slå på «USB-feilsøking».
3. Plugg inn kabelen og trykk «Tillat» (kryss av for «Tillat alltid fra denne datamaskinen»).

Etter det holder det å plugge inn kabelen. Trekker du den ut, går den tilbake til Wi-Fi.
PC-appen bruker Googles `adb` (følger med) til å sende videoen gjennom kabelen.
