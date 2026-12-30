# Hálózati profilok és távsegítési mátrix / Network profiles and remote-support matrix

[English](#english)

## Magyar

2026. december 29. · MIDAS-058 · REMOTE-03, REMOTE-07 · Mérési jegyzőkönyv

### Cél és módszer

A mérés azt vizsgálja, hogyan követi az adaptív vezérlő a hálózat változását. Az agent valódi WebRTC-kapcsolatot és vezérlőt futtat; a böngészőt egy str0m-fél, a kódolót a beállított bitrátájú, szintetikus képkockákat adó küldő helyettesíti. A két fél külön szálon, helyi UDP-n kapcsolódik. A hálózatot a böngésző oldalán egy réteg rontja: késleltetés, ingadozás, csomagvesztés és 150 ms-os pufferrel határolt sávszélesség. A véletlen rögzített magból indul.

Futtatás (a három profil párhuzamosan, nagyjából egy perc):

```text
cargo test -p midas-agent-core --features webrtc --lib -- --ignored --nocapture network_profile
```

A CI ugyanezt futtatja Windowson és Linuxon. A mérés valós idejű, ezért a hibás profilt egyszer megismétli; csak a kétszer egymás után elbukó profil számít hibának. 2026. december 30-án egy lassú Linux-futtatón a célbitráta 161 kb/s-ig esett, és a korlát megszűnése után 29 s alatt ért 1,04 Mb/s-ra, tehát a 30 s-os határt épp nem teljesítette.

### Eredmények

Windows 11-es fejlesztői gép, debug build. A tartományok a szondajavítás utáni öt futás eredményei, közvetlenül a vezérlőnél mérve; a 12%-os veszteségé négy korábbi futásé.

| Profil | Mért érték | Tesztben elfogadott határ |
| --- | --- | --- |
| 600 kb/s-os korlát | a célbitráta 2,0–4,0 s alatt a korlát közelébe vagy alá megy | 10 s |
| Korlátozott szakasz vége | legnagyobb célbitráta 361–532 kb/s, irányváltás nélkül | 690 kb/s, 2 irányváltás |
| Korlát megszűnése | a célbitráta 15–17 s alatt eléri a korlát kétszeresét | 30 s |
| 20% veszteség | 3,0–4,0 s alatt romlott jelzés; megszűnése után legfeljebb 1,0 s-ig marad | 12 s, illetve 9 s |
| 150 ms ± 20 ms útvonal irányonként | mért RTT 282–326 ms; a romlott jelzés 11–12 s után megszűnik, a minőség emelkedik | 240–500 ms, 16 s |
| Képkockák | az elküldöttek legalább 91%-a megérkezik, nem gyűlnek sorba | 85% |

### Megállapítások

- **Pontatlan időzítés Windowson (javítva).** A csatlakozó időtúllépése Windowson 15 ms-ra kerekedett, 1–10 ms-os kérésnél is. A sávszélességet kereső szondák ezért a szándékoltnál jóval lassabban mentek ki, és szabad kapcsolaton is lejjebb vitték a becslést: a minőség 30 s alatt sem tért vissza. Az agent most pontosan vár.
- **Hamis torlódás a saját szonda után (javítva).** A szonda régi csomagokat küld újra, ezért a böngésző néhány másodpercig nagy jittert jelent. A vezérlő ezt torlódásnak vette, és nyugodt kapcsolaton is csökkentette a minőséget. Most a szonda utáni 5 másodperc jitterértékeit kihagyja; a veszteséget és az RTT-t közben is figyeli.
- **Késő statisztika.** Túlterhelt vagy veszteséges kapcsolaton a böngésző 2–8 másodpercig nem kapott új mérést, mert az adatcsatorna újraküldésre várt. A vezérlő ettől még időben reagál. A néző ilyenkor azt írja ki, hogy nincs friss mérés.
- A 12%-os veszteséget az újraküldés nagyrészt elrejti: a mért veszteség az 5%-os küszöb körül mozog, így a romlott jelzés 4–10 s után jelent meg, egy futásban pedig egyáltalán nem. A kép ilyenkor is átjutott.
- Új, állandóan lassabb útvonal 10–12 s-ig torlódásnak látszik, utána ez lesz az alap.

### Amit ez nem igazol

A mérés nem valódi böngészővel, kódolóval és hálózattal készült, nem tartalmaz TURN-relét, képminőséget, olvashatóságot és bemenet–látható válasz időt. Ezeket az alábbi mátrix kézi próbája adja. **A mátrix egyetlen sora sincs még kitöltve; támogatási állítás csak mért sorra épülhet.**

### Kézi mátrix

Minden sornál rögzítendő: commit, Windows-kiadás, böngésző és verzió, kódoló, útvonal (közvetlen vagy TURN), RTT, felbontás és képkockaszám, a bemenet és a látható válasz közti idő (legalább 10 mérés mediánja és maximuma, például 240 kép/s-os telefonos felvételről), a szöveg olvashatósága, eredmény.

| # | Munkamenet | Mód | Helyzet | Kódoló | Útvonal | Eredmény |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | Konzol | normál | asztal, szövegszerkesztés | hardveres | közvetlen | – |
| 2 | Konzol | normál | asztal, szövegszerkesztés | szoftveres | közvetlen | – |
| 3 | Konzol | normál | asztal | bármelyik | TURN | – |
| 4 | Konzol | rendszergazdai | emelt ablak kezelése | bármelyik | közvetlen | – |
| 5 | Konzol | normál, UAC-joggal | UAC-kérdés jelszóval, normál fiókkal | bármelyik | közvetlen | – |
| 6 | Konzol | normál, UAC-joggal | UAC-kérdés rendszergazdai fiókkal | bármelyik | TURN | – |
| 7 | Konzol | normál, majd UAC-joggal | zárolás és feloldás | bármelyik | közvetlen | – |
| 8 | RDP | normál | asztal, leválasztás és visszatérés | bármelyik | közvetlen | – |
| 9 | RDP | rendszergazdai | asztal, UAC-kérdés | bármelyik | TURN | – |
| 10 | Konzol | normál | hálózat szűkítése 600 kb/s-ra, majd felengedése | hardveres és szoftveres | közvetlen és TURN | – |
| 11 | Konzol | normál | váltás Wi-Firől mobilhálózatra | bármelyik | közvetlenről TURN-re | – |
| 12 | Konzol | normál | Chrome, Edge, Firefox és Safari | bármelyik | közvetlen | – |

## English

December 29, 2026 · MIDAS-058 · REMOTE-03, REMOTE-07 · Measurement record

### Goal and method

The measurement shows how the adaptive controller follows a changing network. The agent runs its real WebRTC connection and controller; a str0m peer stands in for the browser, and a sender of synthetic frames at the set bitrate stands in for the encoder. The two sides run on separate threads over loopback UDP. A layer on the browser side impairs the network: delay, jitter, packet loss and a bandwidth limit behind a 150 ms buffer. Randomness starts from a fixed seed.

To run it (three profiles in parallel, about a minute):

```text
cargo test -p midas-agent-core --features webrtc --lib -- --ignored --nocapture network_profile
```

CI runs the same on Windows and Linux. The measurement runs in real time, so a failed profile is repeated once; only a profile that fails twice in a row counts as a failure. On December 30, 2026, on a slow Linux runner, the target bitrate fell to 161 kb/s and reached 1.04 Mb/s 29 s after the limit was gone, so it just missed the 30 s limit.

### Results

Windows 11 development machine, debug build. Ranges cover five runs after the probe fix, measured at the controller itself; the 12% loss comes from four earlier runs.

| Profile | Measured | Limit accepted by the test |
| --- | --- | --- |
| 600 kb/s limit | the target bitrate drops close to or below the limit in 2.0–4.0 s | 10 s |
| End of the limited phase | highest target bitrate 361–532 kb/s, no direction changes | 690 kb/s, 2 direction changes |
| Limit removed | the target bitrate reaches twice the limit in 15–17 s | 30 s |
| 20% loss | shown as degraded in 3.0–4.0 s; clears within 1.0 s after it ends | 12 s and 9 s |
| 150 ms ± 20 ms path each way | measured RTT 282–326 ms; the degraded state clears after 11–12 s and quality rises | 240–500 ms, 16 s |
| Frames | at least 91% of the sent ones arrive, no queue builds up | 85% |

### Findings

- **Coarse timing on Windows (fixed).** Windows rounded the socket timeout up to 15 ms, even for requests of 1–10 ms. The probes that look for bandwidth therefore went out much slower than intended and lowered the estimate even on a free link: quality did not come back within 30 s. The agent now waits precisely.
- **False congestion after our own probe (fixed).** A probe resends old packets, so the browser reports high jitter for a few seconds. The controller took this for congestion and lowered quality on a calm link. It now skips the jitter values of the 5 seconds after a probe, and keeps watching loss and RTT meanwhile.
- **Late statistics.** On a congested or lossy link the browser got no new measurement for 2–8 seconds, because the data channel was waiting for retransmissions. The controller still reacts in time. The viewer says then that there is no fresh measurement.
- Retransmission hides most of a 12% loss: the measured loss stays around the 5% threshold, so the degraded state appeared after 4–10 s, and in one run not at all. The picture still got through.
- A new path that is permanently slower looks congested for 10–12 s, then becomes the baseline.

### What this does not prove

The measurement uses no real browser, encoder or network, and covers no TURN relay, picture quality, readability or input-to-visible-response time. The manual trial of the matrix below provides those. **No row of the matrix has been filled in yet; support claims may rest only on measured rows.**

### Manual matrix

Record for every row: commit, Windows edition, browser and version, encoder, path (direct or TURN), RTT, resolution and frame rate, the time from input to visible response (median and maximum of at least 10 measurements, for example from a 240 fps phone recording), text readability, result.

| # | Session | Mode | Situation | Encoder | Path | Result |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | Console | normal | desktop, text editing | hardware | direct | – |
| 2 | Console | normal | desktop, text editing | software | direct | – |
| 3 | Console | normal | desktop | any | TURN | – |
| 4 | Console | administrative | using an elevated window | any | direct | – |
| 5 | Console | normal with UAC rights | UAC prompt asking for credentials, standard account | any | direct | – |
| 6 | Console | normal with UAC rights | UAC prompt, administrator account | any | TURN | – |
| 7 | Console | normal, then with UAC rights | locking and unlocking | any | direct | – |
| 8 | RDP | normal | desktop, disconnecting and returning | any | direct | – |
| 9 | RDP | administrative | desktop, UAC prompt | any | TURN | – |
| 10 | Console | normal | network limited to 600 kb/s, then released | hardware and software | direct and TURN | – |
| 11 | Console | normal | switching from Wi-Fi to a mobile network | any | direct to TURN | – |
| 12 | Console | normal | Chrome, Edge, Firefox and Safari | any | direct | – |
