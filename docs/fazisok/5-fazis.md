# 5. fázis áttekintése / Phase 5 review

[English](#english)

## Magyar

2026. december 31. · MIDAS-096 · Fázisátnézés

### Eredmény

**Az 5. fázis fejlesztése elkészült, de a fázis nincs lezárva.** Mind a nyolc vállalt bővítés In review: a megvalósítás és az automatizált ellenőrzés kész, a kézi elfogadás hiányzik. A MIDAS-096 addig marad In review, amíg minden kézi bizonyíték meg nem érkezik. A terv vállalt feladatai közül több fejlesztés nincs hátra.

| ID | Bővítés | Issue | Igazolt commit |
| --- | --- | --- | --- |
| MIDAS-088 | Linux grafikus távsegítés X11-en | [#89](https://github.com/Shran21/Midas/issues/89) | [b8d9a5f](https://github.com/Shran21/Midas/commit/b8d9a5fae5036536eb3a8a4ea51c246aafb2af02) |
| MIDAS-089 | Wayland távsegítés és portálengedélyek | [#90](https://github.com/Shran21/Midas/issues/90) | [242244e](https://github.com/Shran21/Midas/commit/242244ea6721acc69671a57b20564cd20c6bb09e) |
| MIDAS-090 | Gyorssegítség telepítés nélkül | [#91](https://github.com/Shran21/Midas/issues/91) | [406bef7](https://github.com/Shran21/Midas/commit/406bef70e79790aa8141e19cd6fbb31804774b3e) |
| MIDAS-091 | Hangátvitel | [#92](https://github.com/Shran21/Midas/issues/92) | [9da8a4f](https://github.com/Shran21/Midas/commit/9da8a4f1b8e7ad5c7a71219b8c2974b868c4cc80) |
| MIDAS-092 | Szabályozott felvétel | [#93](https://github.com/Shran21/Midas/issues/93) | [9f95199](https://github.com/Shran21/Midas/commit/9f95199da6d41cef8997a455abcd59105b123fde) |
| MIDAS-093 | Belépés Entra ID-val és AD FS-sel | [#94](https://github.com/Shran21/Midas/issues/94) | [4d0ecc5](https://github.com/Shran21/Midas/commit/4d0ecc58690809613ec574f47b45590c6e45c4d3) |
| MIDAS-094 | Értesítés telefonra | [#95](https://github.com/Shran21/Midas/issues/95) | [5e0ad44](https://github.com/Shran21/Midas/commit/5e0ad445517c04eae1b2c4fe4156dbe92a510f4d) |
| MIDAS-095 | Ügyfélriport és ütemezett küldés | [#96](https://github.com/Shran21/Midas/issues/96) | [0433f44](https://github.com/Shran21/Midas/commit/0433f4473331d9dc22d5e8dc45c882e1241bf0f4) |

Az igazolt commiton a Windows-, a Linux- és a biztonsági ellenőrzés is sikeres volt.

### Bővítésenként

| Bővítés | Ki használhatja? | Automatizált próba | Ami még hiányzik | Leírás |
| --- | --- | --- | --- | --- |
| Linux X11 | a távsegítés jogai, helyi jóváhagyással | valódi X-kiszolgáló, kép és egérmozgás, telepítés hat rendszeren | ember valódi asztali gépen | [Linux](../linux-tavsegites.md) |
| Wayland | ugyanaz, a rendszer saját engedélyével | utánzott portál, valódi PipeWire-kép | **a feltételben előírt valódi gép** | [Linux](../linux-tavsegites.md) |
| Gyorssegítség | `remote.view` és `remote.control`, helyi jóváhagyással | teljes út a letöltéstől a visszavonásig; hibás és lejárt kód | másik gép, valódi felhasználó, aláírt program | [Gyorssegítség](../gyorssegitseg.md) |
| Hang | `remote.audio`, a felhasználó engedélyével | engedély nélkül és kikapcsolás után nincs csomag | **a szinkron ellenőrzése füllel** | [Hang](../tavsegitesi-kep.md#hang-midas-091) |
| Felvétel | `remote.record`, `recording.read`, `recording.manage`; alapból kikapcsolva | a puffer eldobása, jelszómező, lejárat, idegen kezelő | valódi jelszókérések telepített agenttel | [Felvétel](../felvetel.md) |
| Címtáras belépés | platformadminisztrátor állítja be, csoportonként `access.manage` | hibás tokenek, két ügyfél azonos csoportnévvel | valódi Entra ID és AD FS | [Belépés](../cimtaras-belepes.md) |
| Értesítés | bármely kezelő a saját eszközén, `monitor.read` szerint | az RFC mintapéldája, elvesztett jog, idegen ügyfél | **a feltételben előírt Android és iPhone** | [Értesítések](../ertesitesek.md) |
| Riport | `report.read`, `report.manage` | két ügyfél, visszaolvasott PDF, ismétlés kizárása | valódi postafiók, képernyőolvasó | [Riportok](../riportok.md) |

A `boundaries` próba a bővítések minden új végpontjának jogát is ellenőrzi. A teljes korábbi próbakészlet minden commiton újra lefutott, ez a regressziós bizonyíték. A kézi próbák listája a [végső ellenőrzésben](../vegso-ellenorzes.md) van.

### A kapu feltételei

| Feltétel | Állapot |
| --- | --- |
| Önálló elfogadási próba | Automatizáltan igazolt; a kézi rész hiányzik |
| Jogosultsági próba | Automatizáltan igazolt |
| Regressziós próba | Automatizáltan igazolt; valódi gépeken hiányzik |
| Dokumentáció magyarul és angolul | Kész |
| Minden vállalt feladat ellenőrzött Done | Nem teljesült: nyolc feladat és a 4. fázis zárása In review |

### Mit talált az átnézés?

Az átnézés összevetette a bővítéseket a vészleállítással, az ügyfél törlésével, a megőrzéssel és a jogosultságokkal, és géppel ellenőrizte, hogy a panel mind a 121 végpontot használja.

| Terület | Hiány | Állapot |
| --- | --- | --- |
| Ügyfél törlése | A felvételek titkosított fájljai a szerver lemezén maradtak. | Javítva: a mappájuk is törlődik |
| Felvételek és riport a panelen | Naplójog nélkül nem látszottak, akkor sem, ha a kezelőnek saját joga volt hozzájuk. | Javítva |
| Elküldött riportok címzettjei | Nem volt megőrzési idejük. | Javítva |
| Vészleállítás | A gyorssegítség kódja alatta is beváltható volt, bár távsegítés nem indulhatott. | Javítva: a feloldásig a kód nem váltható be |
| Fenyegetésmodell | Az értesítés és a riportküldés hiányzott belőle. | Pótolva |

### Döntések használatbavétel előtt

- **Felvétel:** csak írásban rögzített céllal és jogalappal kapcsold be; a tennivalók a [leírásban](../felvetel.md) vannak.
- **Gyorssegítség:** aláírás nélkül a Windows figyelmeztet a letöltött programra, ezért a [kódaláírás](../kodalairas.md) után érdemes használni.
- **Pilot:** a bővítések nem feltételei. Egyszerűbb az első ügyfélnél nélkülük indulni, és egyenként bekapcsolni őket.

### Mi következik?

A MIDAS-097–102 csak javaslat: mérföldkövük nincs, és projektgazdai döntés nélkül nem indulnak. A következő lépés a kézi [végső ellenőrzés](../vegso-ellenorzes.md), majd a [pilot](../pilot.md).

## English

December 31, 2026 · MIDAS-096 · Phase review

### Result

**Development of phase 5 is finished, but the phase is not closed.** All eight committed extensions are In review: implementation and automated checks are done, manual acceptance is missing. MIDAS-096 stays In review until all manual evidence has arrived. No development is left among the committed tasks of the plan.

| ID | Extension | Issue | Verified commit |
| --- | --- | --- | --- |
| MIDAS-088 | Graphical Linux remote support on X11 | [#89](https://github.com/Shran21/Midas/issues/89) | [b8d9a5f](https://github.com/Shran21/Midas/commit/b8d9a5fae5036536eb3a8a4ea51c246aafb2af02) |
| MIDAS-089 | Wayland support and portal permissions | [#90](https://github.com/Shran21/Midas/issues/90) | [242244e](https://github.com/Shran21/Midas/commit/242244ea6721acc69671a57b20564cd20c6bb09e) |
| MIDAS-090 | Quick support without installation | [#91](https://github.com/Shran21/Midas/issues/91) | [406bef7](https://github.com/Shran21/Midas/commit/406bef70e79790aa8141e19cd6fbb31804774b3e) |
| MIDAS-091 | Sound | [#92](https://github.com/Shran21/Midas/issues/92) | [9da8a4f](https://github.com/Shran21/Midas/commit/9da8a4f1b8e7ad5c7a71219b8c2974b868c4cc80) |
| MIDAS-092 | Governed recording | [#93](https://github.com/Shran21/Midas/issues/93) | [9f95199](https://github.com/Shran21/Midas/commit/9f95199da6d41cef8997a455abcd59105b123fde) |
| MIDAS-093 | Sign-in with Entra ID and AD FS | [#94](https://github.com/Shran21/Midas/issues/94) | [4d0ecc5](https://github.com/Shran21/Midas/commit/4d0ecc58690809613ec574f47b45590c6e45c4d3) |
| MIDAS-094 | Notifications on phones | [#95](https://github.com/Shran21/Midas/issues/95) | [5e0ad44](https://github.com/Shran21/Midas/commit/5e0ad445517c04eae1b2c4fe4156dbe92a510f4d) |
| MIDAS-095 | Customer reports and scheduled sending | [#96](https://github.com/Shran21/Midas/issues/96) | [0433f44](https://github.com/Shran21/Midas/commit/0433f4473331d9dc22d5e8dc45c882e1241bf0f4) |

The Windows, Linux and security checks all succeeded on the verified commit.

### Each extension

| Extension | Who can use it? | Automated trial | Still missing | Description |
| --- | --- | --- | --- | --- |
| Linux X11 | the rights of remote support, with local consent | a real X server, picture and pointer, installation on six systems | a person at a real desktop | [Linux](../linux-tavsegites.md#english) |
| Wayland | the same, with the system's own permission | a stand-in portal, PipeWire's real picture | **the real device the condition asks for** | [Linux](../linux-tavsegites.md#english) |
| Quick support | `remote.view` and `remote.control`, with local consent | the whole way from download to revocation; wrong and expired codes | another computer, a real user, a signed program | [Quick support](../gyorssegitseg.md#english) |
| Sound | `remote.audio`, once the user allowed it | no packet without permission or after turning it off | **checking by ear that it is in step** | [Sound](../tavsegitesi-kep.md#sound-midas-091) |
| Recording | `remote.record`, `recording.read`, `recording.manage`; off by default | dropping the buffer, password fields, expiry, a foreign operator | real password prompts with an installed agent | [Recording](../felvetel.md#english) |
| Directory sign-in | set up by a platform administrator, groups by `access.manage` | wrong tokens, two customers with the same group name | a real Entra ID and AD FS | [Sign-in](../cimtaras-belepes.md#english) |
| Notifications | any operator on their own device, according to `monitor.read` | the example of the RFC, a lost right, another customer | **the Android phone and iPhone the condition asks for** | [Notifications](../ertesitesek.md#english) |
| Reports | `report.read`, `report.manage` | two customers, a PDF read back, no repetition | a real mailbox, a screen reader | [Reports](../riportok.md#english) |

The `boundaries` trial also checks the right of every new endpoint of the extensions. All earlier trials ran again on every commit; that is the regression evidence. The manual trials are listed in the [final verification](../vegso-ellenorzes.md#english).

### Conditions of the gate

| Condition | State |
| --- | --- |
| Acceptance trial of each | Verified automatically; the manual part is missing |
| Authorization trial | Verified automatically |
| Regression trial | Verified automatically; missing on real devices |
| Documentation in Hungarian and English | Done |
| Every committed task reviewed Done | Not met: eight tasks and the closure of phase 4 are In review |

### What did the review find?

The review compared the extensions with the emergency stop, the deletion of a customer, retention and rights, and checked by machine that the panel uses all 121 endpoints.

| Area | Gap | State |
| --- | --- | --- |
| Deletion of a customer | The encrypted files of recordings stayed on the server's disk. | Fixed: their folder is deleted too |
| Recordings and reports in the panel | They did not show without the audit right, even to an operator with a right of their own to them. | Fixed |
| Recipients of reports sent | They had no retention time. | Fixed |
| Emergency stop | A quick support code could still be used during one, although remote support could not start. | Fixed: codes are refused until it is lifted |
| Threat model | Notifications and the sending of reports were missing from it. | Added |

### Decisions before use

- **Recording:** turn it on only with a purpose and legal basis in writing; the [description](../felvetel.md#english) lists what to do.
- **Quick support:** without a signature Windows warns about the downloaded program, so it is best used after [code signing](../kodalairas.md#english).
- **Pilot:** it does not depend on the extensions. It is simpler to start with the first customer without them and turn them on one by one.

### What comes next?

MIDAS-097–102 are proposals only: they have no milestone and do not start without a decision of the owner. The next step is the manual [final verification](../vegso-ellenorzes.md#english), then the [pilot](../pilot.md#english).
