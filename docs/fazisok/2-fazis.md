# 2. fázis áttekintése / Phase 2 review

[English](#english)

## Magyar

2026. december 29. · MIDAS-060 · Fázisátnézés

### Eredmény

**A 2. fázis fejlesztése elkészült, de a fázis nincs lezárva.** Mind a 19 vállalt feladat In review: a megvalósítás és az automatizált ellenőrzés kész, a kézi elfogadás hiányzik. A projektgazda 2026. november 10-i döntése szerint a kézi próbák a fejlesztés végén történnek, és addig nem akadályozzák a 3. fázist. A MIDAS-060 is In review marad, amíg minden kézi bizonyíték meg nem érkezik.

| ID | Feladat | Issue | Igazolt commit | Visszalépés |
| --- | --- | --- | --- | --- |
| MIDAS-041 | Felhasználó nélküli szerveres hozzáférés szabályzata | [#42](https://github.com/Shran21/Midas/issues/42) | [13e97c9](https://github.com/Shran21/Midas/commit/13e97c990ea87d55cb3b6346a4029271f3f594a9) | a fázisátnézés után |
| MIDAS-042 | DXGI-rögzítés és több monitor | [#43](https://github.com/Shran21/Midas/issues/43) | [940a4ad](https://github.com/Shran21/Midas/commit/940a4ad8e34bfb45d0afb3c0f0a22f4401cda3b1) | a fázisátnézés után |
| MIDAS-043 | NVIDIA hardveres kódoló integráció | [#44](https://github.com/Shran21/Midas/issues/44) | [5387531](https://github.com/Shran21/Midas/commit/53875316c221c6ce51e24f07391de806e9a8461f) | — |
| MIDAS-044 | AMD hardveres kódoló integráció | [#45](https://github.com/Shran21/Midas/issues/45) | [33c4dd8](https://github.com/Shran21/Midas/commit/33c4dd862b3661e96496aa6a0cb8231db30c508e) | — |
| MIDAS-045 | Intel hardveres kódoló integráció | [#46](https://github.com/Shran21/Midas/issues/46) | [df4c8ba](https://github.com/Shran21/Midas/commit/df4c8ba0c07a377bb2506226fd7bddb8fd1620e1) | — |
| MIDAS-046 | Kodekegyeztetés, szoftveres H.264 és adaptív képátvitel | [#47](https://github.com/Shran21/Midas/issues/47) | [2a278a4](https://github.com/Shran21/Midas/commit/2a278a4c8ab0811b3e645469f76260a246170eaf) | — |
| MIDAS-047 | Védett transzport és külön UAC-komponens | [#48](https://github.com/Shran21/Midas/issues/48) | [dccd1e9](https://github.com/Shran21/Midas/commit/dccd1e9778a4468935bdfae50215eaf7462a91a4) | — |
| MIDAS-048 | Adminpanelről indított helyi jóváhagyás | [#49](https://github.com/Shran21/Midas/issues/49) | [2a278a4](https://github.com/Shran21/Midas/commit/2a278a4c8ab0811b3e645469f76260a246170eaf) | — |
| MIDAS-049 | Normál távvezérlés működő UAC-val | [#50](https://github.com/Shran21/Midas/issues/50) | [b2bc779](https://github.com/Shran21/Midas/commit/b2bc7796ec682637fc03779f2340cfed431361de) | — |
| MIDAS-050 | Rendszergazdai távvezérlés és külön engedélyek | [#51](https://github.com/Shran21/Midas/issues/51) | [e6feb7a](https://github.com/Shran21/Midas/commit/e6feb7a01cd146a82e49ae3b8ca2cac8956f548a) | — |
| MIDAS-051 | Helyi leállítás, lejárat és visszavonás | [#52](https://github.com/Shran21/Midas/issues/52) | [7a991b8](https://github.com/Shran21/Midas/commit/7a991b89c90d8b7868a0b9179e22ce4b569ec998) | — |
| MIDAS-052 | TURN-elérés és tiltott célok tesztje | [#53](https://github.com/Shran21/Midas/issues/53) | [4510260](https://github.com/Shran21/Midas/commit/45102603ccb61c116bd039f0337ac89af2be616e) | — |
| MIDAS-053 | Böngészős távsegítő nézet és eszköztár | [#54](https://github.com/Shran21/Midas/issues/54) | [18b6c58](https://github.com/Shran21/Midas/commit/18b6c58dc1aded0b48e63d484c877c6d5f6d6ab6) | — |
| MIDAS-054 | Fizikai billentyűk, szöveg, IME és kurzor | [#55](https://github.com/Shran21/Midas/issues/55) | [470a5a1](https://github.com/Shran21/Midas/commit/470a5a16be3a781bfed356bc1a7beebd2ffacb5b) | — |
| MIDAS-055 | Munkameneten belüli vágólap és fájlátvitel | [#56](https://github.com/Shran21/Midas/issues/56) | [284f9f0](https://github.com/Shran21/Midas/commit/284f9f00ad7631f2b8a542158d8e54e67240a020) | — |
| MIDAS-056 | Chat az aktív távsegítésben | [#57](https://github.com/Shran21/Midas/issues/57) | [9aa3333](https://github.com/Shran21/Midas/commit/9aa33330213b6e5567d80e653fa997883919c9b9) | — |
| MIDAS-057 | Mobilos távvezérlési bevitel | [#58](https://github.com/Shran21/Midas/issues/58) | [d8dc1a1](https://github.com/Shran21/Midas/commit/d8dc1a17a2d89402e24fa3d2b7644ee68595fb83) | — |
| MIDAS-058 | Windows-, UAC-, böngésző- és késleltetési mátrix | [#59](https://github.com/Shran21/Midas/issues/59) | [5ec58c3](https://github.com/Shran21/Midas/commit/5ec58c3812b0ca34b0677c453c39649a8a9e6444) | — |
| MIDAS-059 | A két résztvevős használhatósági próba valódi kapcsolattal | [#60](https://github.com/Shran21/Midas/issues/60) | [cae32c5](https://github.com/Shran21/Midas/commit/cae32c5e4083564c7ee82357c2b111404965c6eb) | — |

Az igazolt commit a feladat utolsó olyan commitja, amelyen a Windows-, a Linux- és a biztonsági ellenőrzés is sikeres volt. A GitHub státuszeseményei szerint minden feladat kihagyás nélkül haladt a Backlog, Ready, In progress és In review állapoton.

### Mit talált az átnézés?

Az átnézés az elfogadási feltételeket összevetette a megvalósítással, és géppel kereste azokat a nyilvános függvényeket, amelyeket csak teszt hív. Olyan részeket talált, amelyek elkészültek és teszteltek voltak, de a kész termékben semmi nem használta őket.

| Feladat | Hiány | Javítás |
| --- | --- | --- |
| MIDAS-041 | A felügyelet nélküli kapcsolat feltételei ellenőrizhetők voltak, de a kapcsolat nem volt elindítható, és üres munkamenetben nem lett volna kép. | A feladat visszakerült In progress állapotba. Indítás a panelről, megújítás a szabályzat szerint, képút az üres munkamenethez (13e97c9). |
| MIDAS-042 | A technikus nem választhatott monitort. A régi asztalra szánt bevitel eldobása nem volt bekötve, így egy leütött billentyű elérhetett egy felugró UAC-ablakot. | A feladat visszakerült In progress állapotba. Monitorválasztó a nézőben, bevitelzár asztalváltáskor (940a4ad). |
| MIDAS-058 | Windowson az agent rövid várakozásai 15 ms-ra kerekedtek, ezért a minőség a hálózat javulása után sem állt vissza. | Még a feladaton belül javítva (5ec58c3), [mérési jegyzőkönyvvel](../meresek/halozati-profilok.md). |
| MIDAS-059 | A panel a kész távvezérlést több helyen későbbi funkcióként, letiltva mutatta. | Még a feladaton belül javítva (cae32c5). |

### A kapu feltételei

| Feltétel | Állapot | Bizonyíték |
| --- | --- | --- |
| Mindkét távvezérlési mód normál és rendszergazdai fiókkal, UAC-val | Megvalósítva; kézi próba hiányzik | MIDAS-046–050; a CI rendszerpróbája valódi SYSTEM-folyamatokkal |
| Helyi leállítás | Megvalósítva; kézi próba hiányzik | MIDAS-051 |
| Külön szabályzatos szerverelérés | Megvalósítva; kézi próba hiányzik | MIDAS-041, adatbázisos integrációs teszt |
| Teljes mátrix elfogadva | Automatizált része kész; a 12 soros kézi mátrix üres | [Hálózati profilok és mátrix](../meresek/halozati-profilok.md) |
| A két felület használhatósága elfogadva | A próba protokollja kész; a próba nincs elvégezve | [Két résztvevős próba](../hasznalhatosag/tavsegites-valodi-kapcsolattal.md) |
| Minden vállalt feladat ellenőrzött Done | Nem teljesült | 19 feladat In review |

A még szükséges kézi bizonyítékok teljes listája a [végső ellenőrzésben](../vegso-ellenorzes.md) van. Sikertelen próba után az érintett feladat visszakerül In progress állapotba, és a ráépülő munkát is újra kell vizsgálni.

### Nyitott pontok

- **Felügyelet nélküli kapcsolat bejelentkezés után:** ha valaki bejelentkezik a szerverre, akár maga a technikus, a kapcsolat véget ér, mert a foglalt asztalhoz helyi jóváhagyás kell. A technikus így csak a bejelentkező képernyőig jut el. Ennek módosítása projektgazdai döntés.
- **Korábbi fázisok be nem kötött részei:** a szerverkódban elkészült, de sem végpont, sem felület nem éri el az auditnapló keresését és ellenőrzését (MIDAS-012), a kezelők címtáras belépésének beállítását (MIDAS-010) és az egyedi szerepkörök létrehozását (MIDAS-011). A tervben nincs hozzájuk külön feladat; a pilot előtt dönteni kell róluk.
- **Képrögzítés:** az egérmutató nincs a képen, HDR-kimenet nem támogatott.
- **Csomagveszteség:** a kb. 12%-os veszteséget az újraküldés nagyrészt elrejti, ezért a romlott hálózat jelzése ilyenkor késhet vagy elmaradhat.
- **Függőségek:** a heti biztonsági futás november 23. és december 28. között új sebezhetőségi közlemények miatt bukott; a csomagfrissítés (c7ad96c) megszüntette. Az összesítéskor nincs nyitott Dependabot- vagy titokriasztás.

### A 3. fázis indulási feltételei

A november 10-i döntés alapján a 3. fázis fejlesztése a MIDAS-060 In review állapota után indulhat, elsőként a MIDAS-061 (verziózott szkriptek és aláírt futtatási felhatalmazás). A kézi elfogadás a pilot (MIDAS-086) és az éles használat előtt kötelező.

## English

December 29, 2026 · MIDAS-060 · Phase review

### Outcome

**Phase 2 development is complete, but the phase is not closed.** All 19 committed tasks are In review: implementation and automated verification are done, manual acceptance is missing. By the project owner's decision of November 10, 2026, the manual trials take place at the end of development and do not block phase 3 until then. MIDAS-060 also stays in review until all manual evidence is in.

| ID | Task | Issue | Verified commit | Return |
| --- | --- | --- | --- | --- |
| MIDAS-041 | Unattended server-access policy | [#42](https://github.com/Shran21/Midas/issues/42) | [13e97c9](https://github.com/Shran21/Midas/commit/13e97c990ea87d55cb3b6346a4029271f3f594a9) | after the phase review |
| MIDAS-042 | DXGI capture and multiple monitors | [#43](https://github.com/Shran21/Midas/issues/43) | [940a4ad](https://github.com/Shran21/Midas/commit/940a4ad8e34bfb45d0afb3c0f0a22f4401cda3b1) | after the phase review |
| MIDAS-043 | NVIDIA hardware encoder integration | [#44](https://github.com/Shran21/Midas/issues/44) | [5387531](https://github.com/Shran21/Midas/commit/53875316c221c6ce51e24f07391de806e9a8461f) | — |
| MIDAS-044 | AMD hardware encoder integration | [#45](https://github.com/Shran21/Midas/issues/45) | [33c4dd8](https://github.com/Shran21/Midas/commit/33c4dd862b3661e96496aa6a0cb8231db30c508e) | — |
| MIDAS-045 | Intel hardware encoder integration | [#46](https://github.com/Shran21/Midas/issues/46) | [df4c8ba](https://github.com/Shran21/Midas/commit/df4c8ba0c07a377bb2506226fd7bddb8fd1620e1) | — |
| MIDAS-046 | Codec negotiation, software H.264 and adaptive video | [#47](https://github.com/Shran21/Midas/issues/47) | [2a278a4](https://github.com/Shran21/Midas/commit/2a278a4c8ab0811b3e645469f76260a246170eaf) | — |
| MIDAS-047 | Protected transport and separate UAC component | [#48](https://github.com/Shran21/Midas/issues/48) | [dccd1e9](https://github.com/Shran21/Midas/commit/dccd1e9778a4468935bdfae50215eaf7462a91a4) | — |
| MIDAS-048 | Admin-initiated local consent | [#49](https://github.com/Shran21/Midas/issues/49) | [2a278a4](https://github.com/Shran21/Midas/commit/2a278a4c8ab0811b3e645469f76260a246170eaf) | — |
| MIDAS-049 | Normal remote control with working UAC | [#50](https://github.com/Shran21/Midas/issues/50) | [b2bc779](https://github.com/Shran21/Midas/commit/b2bc7796ec682637fc03779f2340cfed431361de) | — |
| MIDAS-050 | Administrative control and distinct permissions | [#51](https://github.com/Shran21/Midas/issues/51) | [e6feb7a](https://github.com/Shran21/Midas/commit/e6feb7a01cd146a82e49ae3b8ca2cac8956f548a) | — |
| MIDAS-051 | Local stop, expiry and revocation | [#52](https://github.com/Shran21/Midas/issues/52) | [7a991b8](https://github.com/Shran21/Midas/commit/7a991b89c90d8b7868a0b9179e22ce4b569ec998) | — |
| MIDAS-052 | TURN connectivity and forbidden-destination tests | [#53](https://github.com/Shran21/Midas/issues/53) | [4510260](https://github.com/Shran21/Midas/commit/45102603ccb61c116bd039f0337ac89af2be616e) | — |
| MIDAS-053 | Browser remote-support view and toolbar | [#54](https://github.com/Shran21/Midas/issues/54) | [18b6c58](https://github.com/Shran21/Midas/commit/18b6c58dc1aded0b48e63d484c877c6d5f6d6ab6) | — |
| MIDAS-054 | Physical keys, text, IME and cursor | [#55](https://github.com/Shran21/Midas/issues/55) | [470a5a1](https://github.com/Shran21/Midas/commit/470a5a16be3a781bfed356bc1a7beebd2ffacb5b) | — |
| MIDAS-055 | In-session clipboard and file transfer | [#56](https://github.com/Shran21/Midas/issues/56) | [284f9f0](https://github.com/Shran21/Midas/commit/284f9f00ad7631f2b8a542158d8e54e67240a020) | — |
| MIDAS-056 | Chat during an active support session | [#57](https://github.com/Shran21/Midas/issues/57) | [9aa3333](https://github.com/Shran21/Midas/commit/9aa33330213b6e5567d80e653fa997883919c9b9) | — |
| MIDAS-057 | Mobile remote-control input | [#58](https://github.com/Shran21/Midas/issues/58) | [d8dc1a1](https://github.com/Shran21/Midas/commit/d8dc1a17a2d89402e24fa3d2b7644ee68595fb83) | — |
| MIDAS-058 | Windows/UAC/browser and latency matrix | [#59](https://github.com/Shran21/Midas/issues/59) | [5ec58c3](https://github.com/Shran21/Midas/commit/5ec58c3812b0ca34b0677c453c39649a8a9e6444) | — |
| MIDAS-059 | Two-participant usability trial over a real connection | [#60](https://github.com/Shran21/Midas/issues/60) | [cae32c5](https://github.com/Shran21/Midas/commit/cae32c5e4083564c7ee82357c2b111404965c6eb) | — |

The verified commit is the task's last commit on which the Windows, Linux and security checks all succeeded. According to GitHub's status events, every task went through Backlog, Ready, In progress and In review without skipping a state.

### What the review found

The review compared the acceptance criteria with the implementation and searched by script for public functions that only tests call. It found parts that were finished and tested, but that nothing used in the finished product.

| Task | Gap | Fix |
| --- | --- | --- |
| MIDAS-041 | The conditions of an unattended connection could be checked, but the connection could not be started, and a vacant session would have shown no picture. | The task returned to In progress. Start from the panel, renewal under the policy, a video path for the vacant session (13e97c9). |
| MIDAS-042 | The technician could not choose a monitor. Discarding input meant for the old desktop was not wired in, so a pressed key could reach a UAC prompt that had just appeared. | The task returned to In progress. Monitor selector in the viewer, input gate on a desktop switch (940a4ad). |
| MIDAS-058 | On Windows the agent's short waits were rounded up to 15 ms, so quality did not return after the network improved. | Fixed within the task (5ec58c3), with a [measurement record](../meresek/halozati-profilok.md#english). |
| MIDAS-059 | The panel showed finished remote control in several places as a later feature and disabled. | Fixed within the task (cae32c5). |

### Gate conditions

| Condition | State | Evidence |
| --- | --- | --- |
| Both remote modes with standard and administrator accounts, and UAC | Implemented; manual trial missing | MIDAS-046–050; the CI system trial with real SYSTEM processes |
| Local stop | Implemented; manual trial missing | MIDAS-051 |
| Separately authorized server access | Implemented; manual trial missing | MIDAS-041, database integration test |
| Complete matrix accepted | Automated part done; the 12-row manual matrix is empty | [Network profiles and matrix](../meresek/halozati-profilok.md#english) |
| Usability of both interfaces accepted | Trial protocol ready; trial not performed | [Two-participant trial](../hasznalhatosag/tavsegites-valodi-kapcsolattal.md#english) |
| All committed tasks reviewed Done | Not met | 19 tasks In review |

The full list of manual evidence still needed is in the [final verification](../vegso-ellenorzes.md#english). After a failed trial the affected task returns to In progress, and the work built on it must be re-examined.

### Open points

- **Unattended connection after sign-in:** when somebody signs in to the server, even the technician, the connection ends, because an occupied desktop needs local consent. The technician therefore only reaches the sign-in screen. Changing this is the project owner's decision.
- **Parts of earlier phases that are not wired in:** the server code contains audit search and verification (MIDAS-012), the setup of directory sign-in for operators (MIDAS-010) and the creation of custom roles (MIDAS-011), but no endpoint or interface reaches them. The plan has no separate task for them; they need a decision before the pilot.
- **Capture:** the mouse pointer is not in the picture, and HDR output is not supported.
- **Packet loss:** retransmission hides most of a loss of about 12%, so the degraded-network notice may come late or not at all.
- **Dependencies:** the weekly security run failed between November 23 and December 28 because of newly published advisories; the package update (c7ad96c) resolved it. At the time of this summary there are no open Dependabot or secret alerts.

### Conditions for starting phase 3

By the decision of November 10, phase 3 development may start once MIDAS-060 is In review, beginning with MIDAS-061 (versioned scripts and signed execution grants). Manual acceptance is mandatory before the pilot (MIDAS-086) and production use.
