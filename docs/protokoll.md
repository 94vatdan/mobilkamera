# Protokoll mellom mobil og PC

Med vilje enkel og binær. Ingen JSON i videostrømmen.

## To kanaler

| Kanal | Transport | Port | Brukes til |
|---|---|---|---|
| **Kontroll** | TCP | 27183 | Paring, START/STOP, innstillinger, statistikk |
| **Video** | UDP (trådløst) eller TCP (USB) | 27184 | Selve videoen |

- Fase 0–3 bruker TCP også for video. Det er enklest og godt nok på et godt hjemmenett.
- Fase 4 bytter trådløs video til UDP med feilretting. Over USB beholdes TCP, siden kabelen ikke mister pakker.
- `TCP_NODELAY` er på.

## Finne hverandre og pare
1. Mobilen annonserer `_mobilkamera._tcp` med mDNS. TXT-felt: enhetsnavn, enhets-id, protokollversjon.
2. **Første gang:** PC-en viser en QR-kode med sin IP, port og en engangskode. Mobilen skanner den og kobler til. Begge lagrer en felles nøkkel (utledet med X25519).
3. **Senere:** PC-en finner mobilen med mDNS og kobler til automatisk. Mobiler som ikke er paret, blir avvist.
4. Alt etter paring krypteres med AES-GCM.
5. Fungerer ikke mDNS på nettet ditt (noen rutere blokkerer det), kan du skrive inn mobilens IP manuelt.

## Meldingsformat (kontroll og video over TCP)
Hver melding: en header på 16 byte og deretter data.

| Felt | Størrelse | Beskrivelse |
|---|---|---|
| type | 1 byte | se tabellen under |
| flagg | 1 byte | bit 0 = nøkkelbilde, bit 1 = config (SPS/PPS/VPS) |
| reservert | 2 byte | 0. I `VIDEO` fra mobilapp 0.2.6+: bildets alder i ms da det ble sendt (`0xFFFF` = ukjent) |
| lengde | 4 byte (big endian) | antall byte data |
| pts | 8 byte (big endian) | tidsstempel i mikrosekunder |

## Video over UDP (fase 4)
- Hvert bilde deles i pakker på ≤ 1200 byte (passer i én Wi-Fi-ramme uten oppdeling).
- Pakkehode: bildenummer, pakkenummer, antall pakker, flagg, pts.
- **FEC:** For hver gruppe på N pakker sendes ekstra paritetspakker (Reed-Solomon, ca. 10–20 %). Mister du noen få pakker, kan PC-en gjenskape dem uten å vente.
- Mangler det for mye, ber PC-en om nytt nøkkelbilde (`KEYFRAME`) i stedet for å vente på ny sending.

## Typer (kontrollkanalen)

| Type | Retning | Innhold |
|---|---|---|
| `0x01 HELLO` | begge | protokollversjon, enhetsnavn, kameraer og hva hvert av dem støtter (oppløsninger, fps, zoom, manuell fokus/ISO), kodeker |
| `0x02 START` | PC → mobil | kodek, bredde, høyde, fps, bitrate, kamera-id |
| `0x03 STOP` | PC → mobil | stopp koding og kamera (ingen app bruker det virtuelle kameraet) |
| `0x04 VIDEO` | mobil → PC | én tilgangsenhet (Annex-B NAL-er), bare når video går over TCP |
| `0x05 SET` | begge | endre én innstilling (nøkkel + verdi). Sendes fra den siden der brukeren endret noe, og bekreftes tilbake, så mobil og PC viser det samme |
| `0x06 KEYFRAME` | PC → mobil | be om nytt nøkkelbilde |
| `0x07 PING` | begge | holder forbindelsen i live, måler forsinkelse. Mottakeren sender innholdet uendret tilbake. PC-en sender `MKP1` + egen tid (u64 µs) hvert sekund og måler tur-retur |
| `0x08 STATS` | PC → mobil | pakketap, forsinkelse og mottatt bitrate, hvert sekund. Mobilen bruker dette til automatisk bitrate |
| `0x09 PROFILE` | begge | bytt til en lagret profil (Spill, Høy kvalitet osv.) |

## Regler
- Etter `START` sender mobilen alltid config (SPS/PPS) og et nøkkelbilde først.
- PC-en viser bare det nyeste bildet. Ligger den etter, hopper den over gamle bilder frem til neste nøkkelbilde, så forsinkelsen aldri bygger seg opp.
- Nøkkelbilde hvert 2. sekund, ellers bare når PC-en ber om det.
- **Automatisk bitrate:** Ved over 2 % tap eller økende forsinkelse går bitraten ned 20 %. Etter 5 stabile sekunder går den opp 10 %, men aldri over det brukeren har valgt som maks.

## Ferske bilder framfor alle bilder

Mobilen sender fra en egen tråd med liten sendebuffer (64 KB). Har et bilde ligget i kø
mer enn 100 ms, kastes køen, mobilen ber koderen om et nøkkelbilde, og bildene fram til
det kastes også. PC-en viser da siste gode bilde et øyeblikk og hopper så rett til nåtid,
i stedet for å ligge stadig lenger bak.
