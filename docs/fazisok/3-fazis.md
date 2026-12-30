# 3. fázis áttekintése / Phase 3 review

[English](#english)

## Magyar

2026. december 30. · MIDAS-074 · Fázisátnézés

### Eredmény

**A 3. fázis fejlesztése elkészült, de a fázis nincs lezárva.** Mind a 13 vállalt feladat In review: a megvalósítás és az automatizált ellenőrzés kész, a kézi elfogadás hiányzik. A projektgazda 2026. november 10-i döntése szerint a kézi próbák a fejlesztés végén történnek, és addig nem akadályozzák a 4. fázist. A MIDAS-074 is In review marad, amíg minden kézi bizonyíték meg nem érkezik.

| ID | Feladat | Issue | Igazolt commit |
| --- | --- | --- | --- |
| MIDAS-061 | Verziózott szkriptek és aláírt futtatási felhatalmazás | [#62](https://github.com/Shran21/Midas/issues/62) | [7c375c3](https://github.com/Shran21/Midas/commit/7c375c39f7b6a58283a49c2323d2f43190b601cb) |
| MIDAS-062 | Ütemező, futásállapot és duplikációvédelem | [#63](https://github.com/Shran21/Midas/issues/63) | [67d9fb0](https://github.com/Shran21/Midas/commit/67d9fb0d59f18f43e9768aa0d817dad05beab515) |
| MIDAS-063 | Karbantartási ablakok és szerver-újraindítási profil | [#64](https://github.com/Shran21/Midas/issues/64) | [c3cfd2b](https://github.com/Shran21/Midas/commit/c3cfd2b0ceef9fa46f5ca334dbb2d4b7df5b4dd9) |
| MIDAS-064 | Windows Update jóváhagyás és újraindítás | [#65](https://github.com/Shran21/Midas/issues/65) | [9466187](https://github.com/Shran21/Midas/commit/9466187d3bd8340fa25d5eac8f8c1e9ce3a5845a) |
| MIDAS-065 | Gépszintű és felhasználói alkalmazásfrissítések | [#66](https://github.com/Shran21/Midas/issues/66) | [bf78957](https://github.com/Shran21/Midas/commit/bf789577a84df751ef0f68cf758fdebda0d18131) |
| MIDAS-066 | apt- és dnf-frissítési ciklus | [#67](https://github.com/Shran21/Midas/issues/67) | [2721469](https://github.com/Shran21/Midas/commit/27214696dee3f72c08599c6c87a7ff651e0f64e8) |
| MIDAS-067 | Jóváhagyott MSI- és EXE-csomagok terítése | [#68](https://github.com/Shran21/Midas/issues/68) | [6bbc853](https://github.com/Shran21/Midas/commit/6bbc853a21401b3ebdf1700138e1924a7a00bf15) |
| MIDAS-068 | Riasztáshoz kötött javító feladat | [#69](https://github.com/Shran21/Midas/issues/69) | [19baaa8](https://github.com/Shran21/Midas/commit/19baaa8f3cd037bdcc198be406a6a0ac3f71c471) |
| MIDAS-069 | Külön engedélyű távoli PowerShell és Linux-shell | [#70](https://github.com/Shran21/Midas/issues/70) | [4418e77](https://github.com/Shran21/Midas/commit/4418e77b76685658c3620d63214915f1af642984) |
| MIDAS-070 | Önálló háttérfájlkezelő és folyamat-/szolgáltatásműveletek | [#71](https://github.com/Shran21/Midas/issues/71) | [4e2edf9](https://github.com/Shran21/Midas/commit/4e2edf99ca73658329b443818c7fb932bb39ea81) |
| MIDAS-071 | Tartományba léptetés előellenőrzése és OU-jogosultság | [#72](https://github.com/Shran21/Midas/issues/72) | [fc820e7](https://github.com/Shran21/Midas/commit/fc820e7f576346d15c81fb36be7c1d2fb999997e) |
| MIDAS-072 | Védett offline domain join csomag | [#73](https://github.com/Shran21/Midas/issues/73) | [651192b](https://github.com/Shran21/Midas/commit/651192b639a8f06591746538253aad97153194fe) |
| MIDAS-073 | Domain trust és visszatérés ellenőrzése | [#74](https://github.com/Shran21/Midas/issues/74) | [0aa4a32](https://github.com/Shran21/Midas/commit/0aa4a3202052d052979599b0e8f89f1e26540bdc) |

Az igazolt commiton a Windows-, a Linux- és a biztonsági ellenőrzés is sikeres volt. A GitHub státuszeseményei szerint minden feladat kihagyás nélkül haladt a Backlog, Ready, In progress és In review állapoton.

### A kapu feltételei

| Feltétel | Állapot | Bizonyíték |
| --- | --- | --- |
| Szkriptek | Megvalósítva; kézi próba hiányzik | [Szkriptek](../szkriptek.md): aláírt engedély, ütemezés, automatikus javítás; valódi értelmezők tesztje Windowson és Linuxon |
| Frissítések | Megvalósítva; kézi próba hiányzik | [Frissítések](../frissitesek.md), [csomagok](../csomagok.md): a CI valódi Debian-, Ubuntu- és Rocky Linux-konténerben telepít frissítést; a Windows Update és a WinGet valódi telepítése nincs kipróbálva |
| Önálló háttéreszközök | Megvalósítva; kézi próba hiányzik | [Terminál](../terminal.md), [fájlok és szolgáltatások](../hattereszkozok.md): valódi parancssorok és fájlműveletek tesztje mindkét rendszeren |
| Ellenőrzött tartományba léptetés | Megvalósítva; **valódi tartománnyal nincs kipróbálva** | [Tartományba léptetés](../tartomanyba-leptetes.md): próbacímtár és kitalált gép; tesztdomain jelenleg nincs |
| Hibák, újrapróbálás és újraindítás kezelése | Automatizáltan igazolt; kézi próba hiányzik | Adatbázisos tesztek megszakadt kapcsolattal, ismételt kézbesítéssel, lejárattal, jogvesztéssel és visszatéréssel |
| Minden vállalt feladat ellenőrzött Done | Nem teljesült | 13 feladat In review |

A még szükséges kézi bizonyítékok teljes listája a [végső ellenőrzésben](../vegso-ellenorzes.md) van. Sikertelen próba után az érintett feladat visszakerül In progress állapotba, és a ráépülő munkát is újra kell vizsgálni.

### Közös szabályok, amelyeket az átnézés igazolt

- **Alapból kikapcsolva.** A szkriptfuttatást, az újraindítást, a frissítéseket, az alkalmazásokat, a csomagokat, a terminált, a háttéreszközöket és a tartományba léptetést a gép rendszergazdája külön kapcsolja be. A Windows-telepítő beállításait a CI ellenőrzi.
- **Aláírt, egyszer használható engedély** kell minden gépen végzett művelethez, fajtánként külön aláírási tartománnyal. Más gépre, kapcsolatra vagy célra szóló engedélyt az agent nem fogad el.
- **Egyszer végrehajtva.** A szkript, az újraindítás, a frissítés és a beléptetés tartós naplóba kerül az indítás előtt. Bizonytalan kimenetelt a rendszer egyeztet, nem ismétel.
- **Távsegítés alatt vár** az ütemezett szkript, az automatikus javítás, a frissítés és az újraindítás.
- **Jog a végrehajtáskor.** Az ütemezett munka előtt a kiszolgáló újra ellenőrzi annak a jogát, aki kérte.

### Mit talált az átnézés?

Az átnézés összevetette az elfogadási feltételeket a megvalósítással. Géppel kereste azokat a nyilvános függvényeket, amelyeket csak teszt hív, és azokat a végpontokat, amelyeket a panel nem használ. A 3. fázis feladataiban nem maradt be nem kötött rész.

| Terület | Hiány | Állapot |
| --- | --- | --- |
| Címtár-connector (MIDAS-036) | A connectort csak API-n keresztül lehetett kijelölni, így a tartományba léptetés a panelről nem lett volna használható. | A MIDAS-071 részeként javítva |
| Frissítések (MIDAS-064) | Ha egy telepítés eredménye és az utána futó keresés egyszerre érkezett, a megerősítés a következő keresésig elmaradhatott. | Javítva (4418e77) |
| Panelszöveg | Az elérhetetlen gép súgója a terminált és a fájlkezelést még későbbi funkciónak mondta. | Ezzel az átnézéssel javítva |

### Nyitott pontok

- **Csak API-n elérhető beállítások (1. fázis):** a szabályzatok szerkesztése, a riasztási e-mail-címzettek, valamint a Teams- és Slack-csatornák kezelése. A végpontok működnek és dokumentáltak, de a panelen nincs hozzájuk felület, és a tervben sincs rájuk feladat.
- **A webpanel kiszolgálása:** a panelt eddig csak a fejlesztői kiszolgáló adta ki, a MIDAS-szerver nem. A telepíthető szerverhez ez kell; a MIDAS-075 részeként készül el.
- **Be nem kötött részek (0. fázis):** az auditnapló keresése és ellenőrzése, a kezelők címtáras belépésének beállítása és az egyedi szerepkörök létrehozása. A pilot előtt dönteni kell róluk.
- **Tartományi próba:** elkülönített AD-tesztkörnyezet kell hozzá. Nyitott kérdés az is, hogy a connector gépének magának tartományi tagnak kell-e lennie; a Microsoft leírása erről nem nyilatkozik.
- **Linuxos terminál:** a szolgáltatásfiók termináljából magát teljesen leválasztó program túlélheti a lezárást. A root segédnél ez nem fordulhat elő.
- **Függőségek:** az összesítéskor nincs nyitott Dependabot- vagy titokriasztás.

### A 4. fázis indulási feltételei

A november 10-i döntés alapján a 4. fázis fejlesztése a MIDAS-074 In review állapota után indulhat. A kézi elfogadás, benne a tíz vegyes gép egyhetes próbája, a pilot (MIDAS-086) és az éles használat előtt kötelező.

## English

December 30, 2026 · MIDAS-074 · Phase review

### Outcome

**Phase 3 development is complete, but the phase is not closed.** All 13 committed tasks are In review: implementation and automated verification are done, manual acceptance is missing. By the project owner's decision of November 10, 2026, the manual trials take place at the end of development and do not block phase 4 until then. MIDAS-074 also stays in review until all manual evidence is in.

| ID | Task | Issue | Verified commit |
| --- | --- | --- | --- |
| MIDAS-061 | Versioned scripts and signed execution grants | [#62](https://github.com/Shran21/Midas/issues/62) | [7c375c3](https://github.com/Shran21/Midas/commit/7c375c39f7b6a58283a49c2323d2f43190b601cb) |
| MIDAS-062 | Scheduler, run state and duplicate protection | [#63](https://github.com/Shran21/Midas/issues/63) | [67d9fb0](https://github.com/Shran21/Midas/commit/67d9fb0d59f18f43e9768aa0d817dad05beab515) |
| MIDAS-063 | Maintenance windows and server reboot policy | [#64](https://github.com/Shran21/Midas/issues/64) | [c3cfd2b](https://github.com/Shran21/Midas/commit/c3cfd2b0ceef9fa46f5ca334dbb2d4b7df5b4dd9) |
| MIDAS-064 | Windows Update approvals and reboot handling | [#65](https://github.com/Shran21/Midas/issues/65) | [9466187](https://github.com/Shran21/Midas/commit/9466187d3bd8340fa25d5eac8f8c1e9ce3a5845a) |
| MIDAS-065 | Machine-wide and per-user application updates | [#66](https://github.com/Shran21/Midas/issues/66) | [bf78957](https://github.com/Shran21/Midas/commit/bf789577a84df751ef0f68cf758fdebda0d18131) |
| MIDAS-066 | apt and dnf update cycle | [#67](https://github.com/Shran21/Midas/issues/67) | [2721469](https://github.com/Shran21/Midas/commit/27214696dee3f72c08599c6c87a7ff651e0f64e8) |
| MIDAS-067 | Deploy approved MSI and EXE packages | [#68](https://github.com/Shran21/Midas/issues/68) | [6bbc853](https://github.com/Shran21/Midas/commit/6bbc853a21401b3ebdf1700138e1924a7a00bf15) |
| MIDAS-068 | Alert-triggered remediation job | [#69](https://github.com/Shran21/Midas/issues/69) | [19baaa8](https://github.com/Shran21/Midas/commit/19baaa8f3cd037bdcc198be406a6a0ac3f71c471) |
| MIDAS-069 | Separately authorized PowerShell and Linux shell | [#70](https://github.com/Shran21/Midas/issues/70) | [4418e77](https://github.com/Shran21/Midas/commit/4418e77b76685658c3620d63214915f1af642984) |
| MIDAS-070 | Background files, processes and service operations | [#71](https://github.com/Shran21/Midas/issues/71) | [4e2edf9](https://github.com/Shran21/Midas/commit/4e2edf99ca73658329b443818c7fb932bb39ea81) |
| MIDAS-071 | Domain-join preflight and delegated OU authorization | [#72](https://github.com/Shran21/Midas/issues/72) | [fc820e7](https://github.com/Shran21/Midas/commit/fc820e7f576346d15c81fb36be7c1d2fb999997e) |
| MIDAS-072 | Protected offline domain join package | [#73](https://github.com/Shran21/Midas/issues/73) | [651192b](https://github.com/Shran21/Midas/commit/651192b639a8f06591746538253aad97153194fe) |
| MIDAS-073 | Verify domain trust and agent return | [#74](https://github.com/Shran21/Midas/issues/74) | [0aa4a32](https://github.com/Shran21/Midas/commit/0aa4a3202052d052979599b0e8f89f1e26540bdc) |

On the verified commit the Windows, Linux and security checks all succeeded. According to GitHub's status events, every task went through Backlog, Ready, In progress and In review without skipping a state.

### Gate conditions

| Condition | State | Evidence |
| --- | --- | --- |
| Scripts | Implemented; manual trial missing | [Scripts](../szkriptek.md#english): signed grant, scheduling, automatic remediation; tests of real interpreters on Windows and Linux |
| Updates | Implemented; manual trial missing | [Updates](../frissitesek.md#english), [packages](../csomagok.md#english): CI installs updates in real Debian, Ubuntu and Rocky Linux containers; real installations through Windows Update and WinGet have not been tried |
| Independent background tools | Implemented; manual trial missing | [Terminal](../terminal.md#english), [files and services](../hattereszkozok.md#english): tests of real shells and file operations on both systems |
| Verified domain joining | Implemented; **not tried with a real domain** | [Joining a domain](../tartomanyba-leptetes.md#english): a test directory and a made-up device; there is no test domain at present |
| Failure, retry and reboot handling | Verified automatically; manual trial missing | Database tests with a broken connection, a repeated delivery, expiry, a lost right and a return |
| All committed tasks reviewed Done | Not met | 13 tasks In review |

The full list of manual evidence still needed is in the [final verification](../vegso-ellenorzes.md#english). After a failed trial the affected task returns to In progress, and the work built on it must be re-examined.

### Common rules the review confirmed

- **Off by default.** The device's administrator turns on scripts, restarts, updates, applications, packages, the terminal, the background tools and domain joining one by one. CI checks the settings the Windows installer writes.
- **A signed, single-use grant** is needed for every operation on a device, with a signature domain for each kind. The agent accepts none that is for another device, connection or purpose.
- **Carried out once.** A script, a restart, an update and a join are durably written down before they begin. An uncertain outcome is reconciled, not repeated.
- **Waits during remote support:** scheduled scripts, automatic remediation, updates and restarts.
- **The right at the time of the work.** Before scheduled work the server checks again the right of whoever asked for it.

### What the review found

The review compared the acceptance criteria with the implementation. It searched by script for public functions that only tests call and for endpoints the panel does not use. No part of the phase 3 tasks was left unwired.

| Area | Gap | State |
| --- | --- | --- |
| Directory connector (MIDAS-036) | The connector could only be designated through the API, so joining a domain would not have been usable from the panel. | Fixed as part of MIDAS-071 |
| Updates (MIDAS-064) | When an installation's result and the search after it arrived together, the confirmation could be missing until the next search. | Fixed (4418e77) |
| Panel text | The help of an unreachable device still called the terminal and file management later features. | Fixed with this review |

### Open points

- **Settings reachable only through the API (phase 1):** editing policies, the recipients of alert e-mails, and Teams and Slack channels. The endpoints work and are documented, but the panel has no interface for them, and the plan has no task for one.
- **Serving the web panel:** so far only the development server has served the panel, the MIDAS server has not. An installable server needs it; it is made as part of MIDAS-075.
- **Parts that are not wired in (phase 0):** searching and verifying the audit, setting up directory sign-in for operators, and creating custom roles. They need a decision before the pilot.
- **Domain trial:** it needs an isolated AD test environment. Whether the connector's own device has to be a domain member is also open; Microsoft's documentation does not say.
- **Linux terminal:** a program that detaches itself completely from the service account's terminal may survive its closing. With the root helper this cannot happen.
- **Dependencies:** at the time of this summary there are no open Dependabot or secret alerts.

### Conditions for starting phase 4

By the decision of November 10, phase 4 development may start once MIDAS-074 is In review. Manual acceptance, including the one-week trial with ten mixed devices, is mandatory before the pilot (MIDAS-086) and production use.
