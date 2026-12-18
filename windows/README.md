# Mobilkamera – Windows (fase 1)

Et virtuelt kamera, «Mobilkamera», for Windows 11. Det vises i Discord, Teams, Zoom, OBS og nettleseren.

## Slik virker det
| Del | Hva den gjør |
|---|---|
| `mobilkamera.exe` (tray-app) | Registrerer kameraet mens den kjører, finner mobilen på Wi-Fi (mDNS) og oppdaterer seg selv. Bruker nesten ingenting: noen få MB RAM og 0 % CPU. |
| `mobilkamera_vcam.dll` (kamerakilde) | Lastes av Windows Frame Server **bare når en app åpner kameraet**. Da kobler den til mobilen, sender START, dekoder H.264 og leverer bildene. Når appen lukker kameraet, sendes STOP, og mobilen slår av kameraet. |

Video går rett fra mobilen til DLL-en. Tray-appen gjør bare oppslag og oppdateringer.

## Installere
1. Last ned `mobilkamera-windows.zip` fra siste utgivelse på GitHub og pakk den ut.
2. Høyreklikk Start → **Terminal (administrator)**, gå til mappen og kjør:
   ```
   powershell -ExecutionPolicy Bypass -File .\install.ps1
   ```
3. Åpne Mobilkamera-appen på mobilen (samme Wi-Fi), og velg **Mobilkamera** som kamera i Discord.

Etter dette oppdaterer appen seg selv. Du trenger aldri laste ned en ny versjon for hånd.

## Auto-oppdatering
- Sjekker `latest.json` fra GitHub Releases ved oppstart og hver 6. time, eller når du velger «Se etter oppdateringer nå».
- Filene må ha riktig SHA-256 **og** være signert med din Ed25519-nøkkel (`release-keys/`). Uten gyldig signatur installeres ingenting.
- Oppdateringen venter til ingen app bruker kameraet, så den aldri avbryter en samtale.
- Filene ligger i `C:\ProgramData\Mobilkamera\app`, som din bruker kan skrive til, så det trengs ingen administratorrettigheter ved oppdatering.

## Feilsøking
- Logger: høyreklikk ikonet → «Åpne loggmappen» (`app.log` og `vcam.log`).
- «Kunne ikke lage det virtuelle kameraet»: krever Windows 11, og at `install.ps1` er kjørt som administrator.
- Kameraet viser mørkegrått bilde: mobilen er ikke funnet. Sjekk at appen er åpen på mobilen og at begge er på samme nett. Står IP-en i `C:\ProgramData\Mobilkamera\phone.txt`?

## Bygge selv (på Windows)
Installer Rust (https://rustup.rs), sett `GITHUB_REPO` i `../release.conf` og kjør:
```
powershell -ExecutionPolicy Bypass -File .\build.ps1
```
Vanligvis gjør GitHub Actions dette for deg ved hver utgivelse (se hoved-README).

## Kjente begrensninger i fase 1
- Dekodingen skjer i Windows' H.264-dekoder på CPU, uten GPU. Det koster noen prosent av én kjerne mens kameraet er i bruk. Fase 2 flytter den til GPU-ens videoblokk.
- Fast 1080p30. Innstillinger kommer i fase 3.
- Ingen kryptering eller paring ennå (fase 4).
- Kamera-DLL-en ligger i en mappe din bruker kan skrive til (nødvendig for oppdatering uten admin). Den kjøres av Windows-tjenesten Frame Server. På en PC der bare du bruker kontoen er det greit, men på en delt PC er det en svakhet.
- Ikke testet på en ekte Windows-PC ennå. Koden er typesjekket mot Windows-API-ene.
