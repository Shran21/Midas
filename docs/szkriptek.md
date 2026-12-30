# Szkriptkönyvtár és futtatás / Script library and runs

[English](#english)

## Magyar

2026. december 29. · MIDAS-061, MIDAS-062 · SEC-03, SEC-01, SERVER-01, UI-05, PERF-03

A kezelő a könyvtárban tárolt szkriptet egy online gépen azonnal lefuttathatja, és visszakapja a kimenetet meg a kilépési kódot. Ütemezve több gépre, ismétlődve és offline gépre várakozva is futtathat. Az ütemezett futás betartja a gép [karbantartási ablakát](karbantartas.md).

### Könyvtár

- Az **Automatizálás** nézetben vannak az ügyfél szkriptjei. Nyelv: Windows PowerShell 5.1, PowerShell 7, cmd vagy bash.
- Az elmentett verzió nem módosítható; minden szerkesztés új verziót készít. A szerver adatbázisfiókjának sincs joga verziót átírni vagy törölni. Aki elavult verzióból indult ki, ütközést kap, így nem írja felül más munkáját.
- Egy szkript legfeljebb 64 KiB, időkorlátja 1 másodperc és 1 óra közötti, és legfeljebb 32 paramétere lehet. Titkos paraméterhez nem menthető alapérték.
- Archivált szkript nem futtatható és nem szerkeszthető, de visszaállítható; a verziói megmaradnak.

### Jogosultság

- Írás: `script.manage`, az ügyfél egészére, friss passkeyjel. Az alapszerepkörök közül csak az adminisztrátoré.
- Futtatás: `script.execute` az adott gépre, friss passkeyjel. A futások és a kimenetük megtekintéséhez ugyanez a jog kell, friss passkey nélkül.
- A szerver a jogot a kéréskor és az engedély aláírásakor is ellenőrzi.

### Bekapcsolás a gépen

A futtatás alapból ki van kapcsolva. A gép rendszergazdája az agent `config.json` fájljában a `scripts` értékét `true`-ra állítja, majd újraindítja a szolgáltatást. Az eszközoldalon ekkor a „Szkriptek és feladatok” képesség „Elérhető” lesz.

A szkript az agent szolgáltatásfiókjával fut:

- **Windowson** LocalSystemként, vagyis teljes rendszerjoggal.
- **Linuxon** a korlátozott `midas-agent` fiókkal, a systemd-egység homokozójában. Rendszergazdai műveletre így nem alkalmas; a csomagfrissítés külön megoldása a MIDAS-066 része.

A szkript mindkét rendszeren hozzáfér ahhoz, amihez az agent, így az agent saját kulcsához is. Ezért szkriptet írni csak megbízható adminisztrátor kapjon jogot.

### Aláírt engedély

1. A szerver bejelenti a futást, az agent egyszer használható kihívással és a futtató fiók nevével válaszol.
2. A szerver ehhez a kihíváshoz ír alá engedélyt a kapcsolathoz tartozó Ed25519-kulccsal. Az engedély megnevezi a futást, a kezelőt, az ügyfelet, a gépet, a kapcsolatot, a nyelvet, a fiókot és az időkorlátot, valamint a szkript és a paraméterek SHA-256 kivonatát. Legfeljebb 30 másodpercig érvényes, a kihívástól számítva.
3. Az agent csak akkor indít, ha az engedély minden adata egyezik a sajátjával, és a megérkezett szöveg meg a paraméterek kivonata is megfelel.

Módosított szkript vagy paraméter, lejárt vagy ismételt engedély, más ügyfélhez, géphez vagy korábbi kapcsolathoz tartozó feladat így nem indul el. A távsegítési és a futtatási engedély külön tartományjelölést használ, egymás helyett nem fogadhatók el.

### Futás

- Gépenként egyszerre egy szkript fut. A második kérés elutasított.
- A szöveg csak a szolgáltatásnak elérhető mappába kerül, amely a futás után törlődik. Az értelmezőt az agent rögzített helyről indítja, nem a `PATH` alapján.
- A paraméterek környezeti változóként érkeznek: a `Mappa` paraméter neve `MIDAS_PARAM_Mappa`. Nem kerülnek parancssorba, és a parancsértelmező nem értékeli ki őket.
- Az időkorlát lejártakor, leállításkor és a kapcsolat megszakadásakor a szkript minden általa indított programmal együtt leáll. A háttérben hagyott program a szkript végén is leáll.
- A két kimeneti csatorna együtt legfeljebb 1 MiB; a többit az agent eldobja, és ezt jelzi.
- Ha a kapcsolat megszakad vagy a szerver újraindul, az eredményt a gép visszatérésekor a két fél egyezteti.

### Egyszeri indítás és egyeztetés

Az agent minden futást még a szkript indítása előtt tartósan feljegyez, és a feljegyzett futást soha többé nem indítja el. A feljegyzés a futás azonosítóját és a végét tartalmazza, paramétert, szkriptet és kimenetet nem; 60 napig marad meg. Ha a feljegyzés nem írható, a szkript nem indul el.

Ha a szerver nem hallotta egy futás végét, 30 napon belül megkérdezi a visszatérő agentet:

| Az agent szerint | Eredmény |
| --- | --- |
| lefutott, leállt vagy túllépte az időkorlátot | a valódi vég és kilépési kód kerül be |
| el sem indult | az ütemezett futás a lejáratáig újra várakozik, az azonnali „Nem indult” |
| elindult, de a vége nem ismert, például áramszünet miatt | „Elindult, de megszakadt”; magától nem ismétlődik |
| még leáll | a szerver később újra kérdez |

Az elveszett kimenet nem pótolható, csak a megszakadásig megérkezett része látható.

### Ütemezés

- Az **Automatizálás** nézetben egy szkriptverzió legfeljebb 200 gépre ütemezhető, azonnal vagy legfeljebb egy évre előre, egyszer, naponta vagy hetente. Az ismétlés a helyi időt tartja, óraátállításkor is. A később készült verzió vagy a géplista változása nem módosítja a meglévő ütemezést.
- Gépenként és alkalmanként egy futás készül. Várakozik, amíg a gép elérhető és szabad, legfeljebb a megadott ideig: 5 perc és 7 nap között, napi ismétlésnél legfeljebb 1 napig. Utána lejár. A szerver leállása alatt kimaradt alkalmak közül csak a legkorábbi készül el, a többi kimarad.
- Aktív távsegítés alatt ütemezett szkript nem indul a gépen.
- Létrehozásához minden kiválasztott gépre `script.execute` jog és friss passkey kell. A szerver minden futás előtt újra ellenőrzi a készítő aktuális jogát; letiltott kezelő vagy megvont jog esetén a futás elutasított. Az archivált szkript sem indul el.
- Titkos érték nem ütemezhető, mert a rendszer nem tárolja.
- A várakozó futás az eszközoldalon visszavonható. Az ütemezés leállítása a várakozó futásait is visszavonja, a már futó szkriptet nem állítja le.

### Automatikus javítás

Az **Automatizálás** nézetben szabály köthető egy riasztásfajtához: ha egy gépen ilyen riasztás nyílik, a szabály lefuttatja a megadott szkriptváltozatot. A szabály az egész ügyfélre vagy egy eszközcsoportra szól.

- Szabály egészségriasztásra köthető: leállt szolgáltatás, frissítés, vírusvédelem, titkosítás, tárhely. Elérhetetlen gépre nem, mert azon semmi sem futtatható.
- A riasztásnak előbb a megadott ideig fenn kell állnia (alapból 5 perc). A nyugtázott riasztás már emberi kézben van, arra nem indul semmi.
- Az ismétlődést három korlát fogja: riasztásonként legfeljebb 1–5 futás (alapból 1), ugyanazon a gépen szünet a futások között (alapból 6 óra), és óránként legfeljebb ennyi gépen indulhat (alapból 20). Az utolsó azt akadályozza meg, hogy egy mindenütt jelentkező hiba egyszerre az összes gépen szkriptet indítson. Tíz percen belül visszatérő hiba ugyanannak a riasztásnak számít.
- A futás ugyanazon az úton megy, mint az ütemezett: megvárja a karbantartási ablakot és az aktív távsegítés végét, aláírt engedéllyel és gépenként egyszer indul, legfeljebb egy órát vár. A szabályban külön engedélyezhető, hogy a karbantartási ablakon kívül is fusson.
- Ha a riasztás a várakozás közben megszűnik, valaki nyugtázza, vagy a szabályt kikapcsolják, a még el nem indult futás visszavonódik.
- A futások a riasztás alatt látszanak, az eredményükkel együtt. A riasztást nem a szkript zárja le, hanem a gép következő ellenőrzése, ha a hiba valóban megszűnt.
- A szabályhoz az egész ügyfélre szóló `script.execute` jog és friss passkey kell, a bekapcsoláshoz is. A kikapcsolás és a törlés nem kér passkeyt. A kiszolgáló minden futás előtt újra ellenőrzi a szabály készítőjének jogát. Titkos érték nem adható meg.

### Audit

Rögzített: a szkript létrehozása, új verziója, átnevezése és archiválása, az ütemezés létrehozása és leállítása, a javítószabály létrehozása, ki- és bekapcsolása és törlése, a futás kérése vagy elutasítása, az engedély kiadása és a futás vége. Az utólag egyeztetett vég külön bejegyzést kap. A futásnál szerepel a szkript, a verzió, a kivonat, a paraméterek, az engedélynél a futtató fiók is. Titkos paraméter értéke, a szkript szövege és a kimenet nem kerül az auditba. Titkos érték az adatbázisba sem kerül, de a szkript kiírhatja a kimenetére; ezt a szkript írójának kell elkerülnie.

### API

| Végpont | Művelet |
| --- | --- |
| `GET`, `POST /api/tenants/{id}/scripts` | lista, új szkript |
| `GET`, `PUT …/scripts/{szkript}` | verziók listája; név, leírás, archiválás |
| `POST …/scripts/{szkript}/versions` | új verzió |
| `GET …/scripts/{szkript}/versions/{n}` | egy verzió teljes tartalma |
| `GET …/devices/{gép}/scripts` | a gépen futtatható szkriptek |
| `GET`, `POST …/devices/{gép}/script-runs` | korábbi futások, indítás |
| `GET`, `DELETE …/script-runs/{futás}` | állapot és kimenet, leállítás vagy visszavonás |
| `GET`, `POST /api/tenants/{id}/script-jobs` | ütemezések, új ütemezés |
| `DELETE …/script-jobs/{ütemezés}` | ütemezés leállítása |
| `GET`, `POST /api/tenants/{id}/remediations` | javítószabályok, új szabály |
| `PUT`, `DELETE …/remediations/{szabály}` | be- és kikapcsolás, törlés |

### Ellenőrzés

Az agent motorjának tesztjei a módosított, lejárt, ismételt és idegen feladat elutasítását, a kimenethatárt, az egyidejűséget és a leállítást vizsgálják. A Windows- és a Linux-futtató tesztje valódi szkriptet indít. Az adatbázisos teszt a panel API-jától a valódi agentkapcsolaton át követi a futást, a jogvesztést, a titkok kizárását és az auditot, az ütemezett futásoknál pedig a várakozást, a lejáratot, a megszakított kapcsolatot és az ismételt kézbesítést. A PowerShell 7 tesztje ott fut, ahol telepítve van, így a CI mindkét rendszerén. A telepített agenten végzett próba a [végső ellenőrzés](vegso-ellenorzes.md) része.

## English

December 29, 2026 · MIDAS-061, MIDAS-062 · SEC-03, SEC-01, SERVER-01, UI-05, PERF-03

An operator can run a script from the library on one online device at once, and gets back its output and exit code. Scheduled scripts can also run on several devices, repeatedly, and wait for an offline device. Scheduled runs obey the device's [maintenance window](karbantartas.md#english).

### Library

- The **Automation** view holds the customer's scripts. Languages: Windows PowerShell 5.1, PowerShell 7, cmd or bash.
- A saved version never changes; every edit makes a new one. Even the server's database account may not rewrite or delete a version. Whoever started from an outdated version gets a conflict, so nobody overwrites another person's work.
- A script is at most 64 KiB, has a time limit between 1 second and 1 hour, and at most 32 parameters. A secret parameter cannot have a stored default.
- An archived script can be neither run nor edited, but it can be restored; its versions remain.

### Permissions

- Writing: `script.manage` for the whole customer, with a fresh passkey. Of the built-in roles only the administrator has it.
- Running: `script.execute` for the device, with a fresh passkey. Viewing runs and their output needs the same permission, without a fresh passkey.
- The server checks the permission when asked and again when it signs the grant.

### Turning it on for a device

Running scripts is off by default. An administrator of the device sets `scripts` to `true` in the agent's `config.json` and restarts the service. The "Scripts and jobs" capability on the device page then shows "Available".

The script runs as the agent's service account:

- **On Windows** as LocalSystem, that is with full system rights.
- **On Linux** as the restricted `midas-agent` account, inside the systemd unit's sandbox. It therefore does not suit administrative work; package updates get their own solution in MIDAS-066.

On both systems the script can reach whatever the agent can, including the agent's own key. Give the right to write scripts only to trusted administrators.

### Signed grant

1. The server announces the run, and the agent answers with a single-use challenge and the name of the account scripts run as.
2. The server signs a grant for that challenge with the connection's Ed25519 key. The grant names the run, the operator, the customer, the device, the connection, the language, the account and the time limit, and the SHA-256 digests of the script and its parameters. It is valid for at most 30 seconds, counted from the challenge.
3. The agent starts the script only when every item of the grant matches its own, and the text and parameters that arrived match their digests.

A changed script or parameter, an expired or repeated grant, and a job for another customer, another device or an earlier connection therefore do not start. Remote-support and run grants use separate signature domains and are not accepted in place of each other.

### A run

- One script runs on a device at a time. A second request is refused.
- The text goes into a directory only the service can reach, which is removed after the run. The agent starts the interpreter from a fixed place, not through `PATH`.
- Parameters arrive as environment variables: the parameter `Folder` is `MIDAS_PARAM_Folder`. They never enter a command line, and the shell does not evaluate them.
- At the time limit, on a stop request and when the connection breaks, the script ends with every program it started. A program left in the background also ends with the script.
- The two output streams together are at most 1 MiB; the agent drops the rest and says so.
- When the connection breaks or the server restarts, both sides reconcile the result once the device returns.

### Starting once, and reconciliation

The agent writes every run down durably before its script starts, and never starts a run it has written down again. The record holds the run's identifier and its ending, never a parameter, the script or the output; it is kept for 60 days. If the record cannot be written, the script does not start.

When the server did not hear the end of a run, it asks the returning agent within 30 days:

| The agent says | Result |
| --- | --- |
| it ended, was stopped or exceeded the time limit | the real ending and exit code are stored |
| it never started | a scheduled run waits again until it expires, an immediate one "Did not start" |
| it started, but its end is unknown, for example after a power cut | "Started but was interrupted"; it is not repeated by itself |
| it is still stopping | the server asks again later |

Lost output cannot be recovered; only what arrived before the interruption is shown.

### Scheduling

- In the **Automation** view one script version can be scheduled for at most 200 devices, at once or up to a year ahead, once, daily or weekly. Repetition keeps the local time, also when the clocks change. A later version or a change in the list of devices does not alter an existing schedule.
- Each device gets one run per occurrence. It waits until the device is reachable and free, at most for the given time: between 5 minutes and 7 days, for daily repetition at most 1 day. Then it expires. Of the occurrences missed while the server was down only the earliest is created; the others are skipped.
- No scheduled script starts on a device during active remote support.
- Creating a schedule needs `script.execute` on every chosen device and a fresh passkey. Before every run the server checks the creator's current right again; a disabled operator or a withdrawn right means that the run is refused. An archived script does not start either.
- A secret value cannot be scheduled, because it is not stored.
- A waiting run can be withdrawn on the device page. Stopping a schedule also withdraws its waiting runs; it does not stop a script that is already running.

### Automatic remediation

In the **Automation** view a rule can be tied to a kind of alert: when such an alert opens on a device, the rule runs the given script version. A rule covers the whole customer or one device group.

- A rule can answer health alerts: a stopped service, updates, antivirus, encryption, storage. It cannot answer an unreachable device, because nothing can run on it.
- The alert first has to last for the given time (5 minutes by default). An acknowledged alert is already in a person's hands, so nothing starts for it.
- Three limits control repetition: at most 1–5 runs for one alert (1 by default), a pause between runs on the same device (6 hours by default), and the number of devices it may start on within an hour (20 by default). The last one keeps a fault that shows up everywhere from starting a script on every device at once. A fault that returns within ten minutes counts as the same alert.
- The run takes the same route as a scheduled one: it waits for the maintenance window and the end of active remote support, starts with a signed grant and once per device, and waits for at most an hour. A rule can separately allow running outside the maintenance window.
- When the alert goes away while the run waits, somebody acknowledges it, or the rule is turned off, the run that has not started is withdrawn.
- The runs show under the alert together with their results. The script does not close the alert; the device's next check does, when the fault is really gone.
- A rule needs the customer-wide `script.execute` right and a fresh passkey, also for turning it on. Turning it off and removing it do not ask for a passkey. The server checks the right of the rule's creator again before every run. A secret value cannot be given.

### Audit

Recorded: creating, versioning, renaming and archiving a script, creating and stopping a schedule, creating, switching and removing a remediation rule, the request for a run or its refusal, issuing the grant, and the end of the run. An ending reconciled later gets an entry of its own. A run's entry names the script, version, digest and parameters, and the grant's entry also the account. The value of a secret parameter, the script's text and the output never enter the audit. A secret value does not reach the database either, but the script itself may print it; its author has to avoid that.

### API

| Endpoint | Operation |
| --- | --- |
| `GET`, `POST /api/tenants/{id}/scripts` | list, new script |
| `GET`, `PUT …/scripts/{script}` | list of versions; name, description, archiving |
| `POST …/scripts/{script}/versions` | new version |
| `GET …/scripts/{script}/versions/{n}` | the full content of one version |
| `GET …/devices/{device}/scripts` | the scripts that can run on the device |
| `GET`, `POST …/devices/{device}/script-runs` | earlier runs, start |
| `GET`, `DELETE …/script-runs/{run}` | state and output, stop or withdraw |
| `GET`, `POST /api/tenants/{id}/script-jobs` | schedules, new schedule |
| `DELETE …/script-jobs/{job}` | stop a schedule |
| `GET`, `POST /api/tenants/{id}/remediations` | remediation rules, new rule |
| `PUT`, `DELETE …/remediations/{rule}` | turn on or off, remove |

### Verification

The tests of the agent's engine cover refusing changed, expired, repeated and foreign jobs, the output limit, concurrency and stopping. The Windows and Linux runner tests start real scripts. The database test follows a run from the panel API over a real agent connection, including a lost permission, the exclusion of secrets and the audit, and for scheduled runs the waiting, the expiry, a broken connection and a repeated delivery. The PowerShell 7 test runs where it is installed, which includes CI on both systems. The trial on an installed agent is part of the [final verification](vegso-ellenorzes.md#english).
