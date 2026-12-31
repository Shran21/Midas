# 4. fázis áttekintése / Phase 4 review

[English](#english)

## Magyar

2026. december 31. · MIDAS-087 · Fázisátnézés

### Eredmény

**A 4. fázis fejlesztése elkészült, de a fázis nincs lezárva, és a pilot nem indult el.** Mind a 12 vállalt feladat In review: a megvalósítás és az automatizált ellenőrzés kész, a kézi elfogadás hiányzik. A MIDAS-087 addig marad In review, amíg minden kézi bizonyíték, köztük az egy hónapos pilot is, meg nem érkezik.

| ID | Feladat | Issue | Igazolt commit |
| --- | --- | --- | --- |
| MIDAS-075 | Linux-szervertelepítő és ellenőrzött csomagtárolók | [#76](https://github.com/Shran21/Midas/issues/76) | [a0ad87c](https://github.com/Shran21/Midas/commit/a0ad87c3ca0dc7907898f1324cb9edfeea66d034) |
| MIDAS-076 | Windows-szervertelepítő és szolgáltatásfiókok | [#77](https://github.com/Shran21/Midas/issues/77) | [79a3861](https://github.com/Shran21/Midas/commit/79a3861773a1d5ba3f9ca7e691a6a5951d75ff9b) |
| MIDAS-077 | Védett kódaláírás és telepítési reputációs próba | [#78](https://github.com/Shran21/Midas/issues/78) | [22ac702](https://github.com/Shran21/Midas/commit/22ac702a8652c869346f640fcfc9f40a04528fff) |
| MIDAS-078 | Aláírt agentönfrissítés, gyűrűk és visszaállás | [#79](https://github.com/Shran21/Midas/issues/79) | [bf4b2d1](https://github.com/Shran21/Midas/commit/bf4b2d1c5383aca5b78f258c100c469c020212cc) |
| MIDAS-079 | Külső ellenőrzőpont és auditlánc | [#80](https://github.com/Shran21/Midas/issues/80) | [1e71db6](https://github.com/Shran21/Midas/commit/1e71db63a4315ae60a58826960212a24d85dea26) |
| MIDAS-080 | Mentés és teljes visszaállítás másik gépen | [#81](https://github.com/Shran21/Midas/issues/81) | [ca6487a](https://github.com/Shran21/Midas/commit/ca6487a9ea9ec4efce556060fd1734cd3d0dd85a) |
| MIDAS-081 | SBOM, kiadási aláírás és buildigazolás | [#82](https://github.com/Shran21/Midas/issues/82) | [bf4b2d1](https://github.com/Shran21/Midas/commit/bf4b2d1c5383aca5b78f258c100c469c020212cc) |
| MIDAS-082 | Ügyfél- és globális vészleállítás | [#83](https://github.com/Shran21/Midas/issues/83) | [1e71db6](https://github.com/Shran21/Midas/commit/1e71db63a4315ae60a58826960212a24d85dea26) |
| MIDAS-083 | Független biztonsági felülvizsgálat és javítás | [#84](https://github.com/Shran21/Midas/issues/84) | [900b10e](https://github.com/Shran21/Midas/commit/900b10eb1704c473cf31a7239d241731ea6392e2) |
| MIDAS-084 | Ügyfelenkénti adatkezelés és megőrzési szabályok | [#85](https://github.com/Shran21/Midas/issues/85) | [bf4b2d1](https://github.com/Shran21/Midas/commit/bf4b2d1c5383aca5b78f258c100c469c020212cc) |
| MIDAS-085 | Platform-, terhelési és használhatósági regresszió | [#86](https://github.com/Shran21/Midas/issues/86) | [8078e36](https://github.com/Shran21/Midas/commit/8078e3620b2b1fe855ada5d88bd987b3743472c8) |
| MIDAS-086 | Első ügyfél bevezetése és pilotüzem | [#87](https://github.com/Shran21/Midas/issues/87) | [f42e755](https://github.com/Shran21/Midas/commit/f42e755c30fa90bc7af738906d181d0ee03d06e4) |

Az igazolt commiton a Windows-, a Linux- és a biztonsági ellenőrzés is sikeres volt.

### A kapu feltételei

| Feltétel | Állapot | Bizonyíték |
| --- | --- | --- |
| Biztonsági próbák elfogadva | **Külső vizsgálat hiányzik** | [Fenyegetésmodell és belső átnézés](../fenyegetesmodell.md); a `boundaries` próba minden végpont jogát ellenőrzi |
| Visszaállítási próbák elfogadva | Automatizáltan igazolt; kézi próba hiányzik | [Mentés](../mentes.md): a CI hat Linux-rendszeren és két Windows Serveren állít vissza kiürített gépre |
| Kritikus és magas kockázatú hibák javítva | A belső átnézés egy magas találata javítva; a külső vizsgálaté még ismeretlen | [Találatok](../fenyegetesmodell.md) |
| Tíz vegyes gép egyhetes próbája | Nem történt meg | [Próbamenet](../meresek/tesztflotta.md) |
| Az első ügyfél egy hónapos, incidensmentes pilotja | Nem indult el | [Pilot](../pilot.md) |
| Minden vállalt feladat ellenőrzött Done | Nem teljesült | 12 feladat In review |

A szükséges kézi bizonyítékok teljes listája a [végső ellenőrzésben](../vegso-ellenorzes.md) van.

### Mit talált az átnézés?

Az átnézés összevetette az elfogadási feltételeket a megvalósítással, és géppel kereste a panel által nem használt végpontokat és a csak tesztből hívott függvényeket.

| Terület | Hiány | Állapot |
| --- | --- | --- |
| Riasztások (1. fázis) | A címzetteket és a Teams- és Slack-csatornákat csak API-n lehetett beállítani, holott a pilothoz kellenek. | Javítva: **Kit értesítsünk?** kártya |
| Háttérmunka (PERF-03) | Az agent ütemezett gyűjtései távsegítés alatt is futottak. | Javítva (MIDAS-085) |
| Kezelői fiókok | Kilépő kezelő fiókját nem lehetett letiltani. | Javítva (MIDAS-083) |

### Döntést kérő pontok a pilot előtt

- **Szabályzatok:** a panelen csak a megőrzés, az agent frissítési köre, a karbantartási ablak és a felügyelet nélküli hozzáférés állítható. A többi szabályzat, például az offline riasztás késleltetése, csak API-n érhető el; az alapértékek használhatók.
- **Kezelők címtáras belépése:** azóta elkészült Entra ID-hoz és AD FS-hez ([5. fázis](5-fazis.md)); a pilothoz nem szükséges.
- **Egyedi szerepkörök, tartalék jelszavas belépés:** a szerverben megvannak, de sem a panelen, sem parancsból nem állíthatók be, ezért ma nem használhatók. Passkeyjel, helyreállító kódokkal és a három beépített szerepkörrel a pilot nélkülük is megy.
- **A tulajdonos kulcsai:** kiadói kulcs, kódaláíró tanúsítvány, csomagtároló címe és GPG-kulcsa, valamint a `release` környezet jóváhagyója.
- **Windows Server 2016:** támogatása 2027. január 12-én véget ér, a pilotba nem ajánlott.

### Az 5. fázis indulási feltételei

A november 10-i döntés alapján az 5. fázis fejlesztése a MIDAS-087 In review állapota után indulhat. Az éles használat előtt minden kézi bizonyíték kötelező. A pilot tapasztalatai az 5. fázis sorrendjét megváltoztathatják.

## English

December 31, 2026 · MIDAS-087 · Phase review

### Result

**Development of phase 4 is finished, but the phase is not closed, and the pilot has not started.** All 12 committed tasks are In review: implementation and automated checks are done, manual acceptance is missing. MIDAS-087 stays In review until all manual evidence has arrived, the month-long pilot included.

| ID | Task | Issue | Verified commit |
| --- | --- | --- | --- |
| MIDAS-075 | Linux server installer and verified package repositories | [#76](https://github.com/Shran21/Midas/issues/76) | [a0ad87c](https://github.com/Shran21/Midas/commit/a0ad87c3ca0dc7907898f1324cb9edfeea66d034) |
| MIDAS-076 | Windows server installer and service accounts | [#77](https://github.com/Shran21/Midas/issues/77) | [79a3861](https://github.com/Shran21/Midas/commit/79a3861773a1d5ba3f9ca7e691a6a5951d75ff9b) |
| MIDAS-077 | Protected code signing and distribution reputation tests | [#78](https://github.com/Shran21/Midas/issues/78) | [22ac702](https://github.com/Shran21/Midas/commit/22ac702a8652c869346f640fcfc9f40a04528fff) |
| MIDAS-078 | Signed agent updates, rings and rollback | [#79](https://github.com/Shran21/Midas/issues/79) | [bf4b2d1](https://github.com/Shran21/Midas/commit/bf4b2d1c5383aca5b78f258c100c469c020212cc) |
| MIDAS-079 | External checkpoints and audit chain | [#80](https://github.com/Shran21/Midas/issues/80) | [1e71db6](https://github.com/Shran21/Midas/commit/1e71db63a4315ae60a58826960212a24d85dea26) |
| MIDAS-080 | Backup and full recovery on another host | [#81](https://github.com/Shran21/Midas/issues/81) | [ca6487a](https://github.com/Shran21/Midas/commit/ca6487a9ea9ec4efce556060fd1734cd3d0dd85a) |
| MIDAS-081 | SBOM, release signatures and build provenance | [#82](https://github.com/Shran21/Midas/issues/82) | [bf4b2d1](https://github.com/Shran21/Midas/commit/bf4b2d1c5383aca5b78f258c100c469c020212cc) |
| MIDAS-082 | Customer and global emergency stop | [#83](https://github.com/Shran21/Midas/issues/83) | [1e71db6](https://github.com/Shran21/Midas/commit/1e71db63a4315ae60a58826960212a24d85dea26) |
| MIDAS-083 | Independent security review and remediation | [#84](https://github.com/Shran21/Midas/issues/84) | [900b10e](https://github.com/Shran21/Midas/commit/900b10eb1704c473cf31a7239d241731ea6392e2) |
| MIDAS-084 | Customer data-handling and retention arrangements | [#85](https://github.com/Shran21/Midas/issues/85) | [bf4b2d1](https://github.com/Shran21/Midas/commit/bf4b2d1c5383aca5b78f258c100c469c020212cc) |
| MIDAS-085 | Platform, load and usability regression checks | [#86](https://github.com/Shran21/Midas/issues/86) | [8078e36](https://github.com/Shran21/Midas/commit/8078e3620b2b1fe855ada5d88bd987b3743472c8) |
| MIDAS-086 | First customer deployment and pilot operation | [#87](https://github.com/Shran21/Midas/issues/87) | [f42e755](https://github.com/Shran21/Midas/commit/f42e755c30fa90bc7af738906d181d0ee03d06e4) |

The Windows, Linux and security checks all succeeded on the verified commit.

### Conditions of the gate

| Condition | State | Evidence |
| --- | --- | --- |
| Security trials accepted | **External review missing** | [Threat model and internal review](../fenyegetesmodell.md#english); the `boundaries` trial checks the permission of every endpoint |
| Restoration trials accepted | Verified automatically; manual trial missing | [Backup](../mentes.md#english): CI restores onto an emptied machine on six Linux systems and two Windows Servers |
| Critical and high risk defects fixed | The one high finding of the internal review is fixed; those of the external review are not known yet | [Findings](../fenyegetesmodell.md#english) |
| One-week trial with ten mixed devices | Not performed | [Trial](../meresek/tesztflotta.md#english) |
| The first customer's month-long pilot without incidents | Not started | [Pilot](../pilot.md#english) |
| Every committed task reviewed Done | Not met | 12 tasks In review |

The complete list of the manual evidence needed is in the [final verification](../vegso-ellenorzes.md#english).

### What did the review find?

The review compared the acceptance criteria with the implementation, and searched by machine for endpoints the panel does not use and functions only tests call.

| Area | Gap | State |
| --- | --- | --- |
| Alerts (phase 1) | Recipients and the Teams and Slack channels could be set only through the API, although the pilot needs them. | Fixed: **Who gets notified?** card |
| Background work (PERF-03) | The agent's scheduled collecting ran during remote support too. | Fixed (MIDAS-085) |
| Operator accounts | The account of an operator who left could not be disabled. | Fixed (MIDAS-083) |

### Points to decide before the pilot

- **Policies:** the panel sets only retention, the agent's update ring, maintenance windows and unattended access. The other policies, such as the delay of the offline alert, are reachable only through the API; the defaults are usable.
- **Directory sign-in of operators:** finished since then for Entra ID and AD FS ([phase 5](5-fazis.md#english)); the pilot does not need it.
- **Custom roles, fallback sign-in with a password:** the server has them, but neither the panel nor a command can set them up, so they cannot be used today. The pilot works without them, with passkeys, recovery codes and the three built-in roles.
- **The owner's keys:** publisher key, code-signing certificate, address and GPG key of the package repository, and the approver of the `release` environment.
- **Windows Server 2016:** its support ends on January 12, 2027; not recommended for the pilot.

### Conditions for starting phase 5

By the November 10 decision, development of phase 5 may start once MIDAS-087 is In review. All manual evidence is mandatory before production use. Experience from the pilot may change the order of phase 5.
