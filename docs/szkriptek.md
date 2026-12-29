# Szkriptkönyvtár és futtatás / Script library and runs

[English](#english)

## Magyar

2026. december 29. · MIDAS-061 · SEC-03, SEC-01, SERVER-01

A kezelő a könyvtárban tárolt szkriptet egy online gépen azonnal lefuttathatja, és visszakapja a kimenetet meg a kilépési kódot. Az ütemezés, a csoportos és az offline gépre várakozó futtatás a MIDAS-062 része.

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
- Ha a kapcsolat megszakad vagy a szerver újraindul, a futás állapota „az eredmény nem ismert”. Az állapot egyeztetése a MIDAS-062 része.

### Audit

Rögzített: a szkript létrehozása, új verziója, átnevezése és archiválása, a futás kérése vagy elutasítása, az engedély kiadása és a futás vége. A futásnál szerepel a szkript, a verzió, a kivonat, a paraméterek, az engedélynél a futtató fiók is. Titkos paraméter értéke, a szkript szövege és a kimenet nem kerül az auditba. Titkos érték az adatbázisba sem kerül, de a szkript kiírhatja a kimenetére; ezt a szkript írójának kell elkerülnie.

### API

| Végpont | Művelet |
| --- | --- |
| `GET`, `POST /api/tenants/{id}/scripts` | lista, új szkript |
| `GET`, `PUT …/scripts/{szkript}` | verziók listája; név, leírás, archiválás |
| `POST …/scripts/{szkript}/versions` | új verzió |
| `GET …/scripts/{szkript}/versions/{n}` | egy verzió teljes tartalma |
| `GET …/devices/{gép}/scripts` | a gépen futtatható szkriptek |
| `GET`, `POST …/devices/{gép}/script-runs` | korábbi futások, indítás |
| `GET`, `DELETE …/script-runs/{futás}` | állapot és kimenet, leállítás |

### Ellenőrzés

Az agent motorjának tesztjei a módosított, lejárt, ismételt és idegen feladat elutasítását, a kimenethatárt, az egyidejűséget és a leállítást vizsgálják. A Windows- és a Linux-futtató tesztje valódi szkriptet indít. Az adatbázisos teszt a panel API-jától a valódi agentkapcsolaton át követi a futást, a jogvesztést, a titkok kizárását és az auditot. A PowerShell 7 tesztje ott fut, ahol telepítve van, így a CI mindkét rendszerén. A telepített agenten végzett próba a [végső ellenőrzés](vegso-ellenorzes.md) része.

## English

December 29, 2026 · MIDAS-061 · SEC-03, SEC-01, SERVER-01

An operator can run a script from the library on one online device at once, and gets back its output and exit code. Schedules, groups and runs that wait for an offline device belong to MIDAS-062.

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
- When the connection breaks or the server restarts, the run shows "the result is unknown". Reconciling the state belongs to MIDAS-062.

### Audit

Recorded: creating, versioning, renaming and archiving a script, the request for a run or its refusal, issuing the grant, and the end of the run. A run's entry names the script, version, digest and parameters, and the grant's entry also the account. The value of a secret parameter, the script's text and the output never enter the audit. A secret value does not reach the database either, but the script itself may print it; its author has to avoid that.

### API

| Endpoint | Operation |
| --- | --- |
| `GET`, `POST /api/tenants/{id}/scripts` | list, new script |
| `GET`, `PUT …/scripts/{script}` | list of versions; name, description, archiving |
| `POST …/scripts/{script}/versions` | new version |
| `GET …/scripts/{script}/versions/{n}` | the full content of one version |
| `GET …/devices/{device}/scripts` | the scripts that can run on the device |
| `GET`, `POST …/devices/{device}/script-runs` | earlier runs, start |
| `GET`, `DELETE …/script-runs/{run}` | state and output, stop |

### Verification

The tests of the agent's engine cover refusing changed, expired, repeated and foreign jobs, the output limit, concurrency and stopping. The Windows and Linux runner tests start real scripts. The database test follows a run from the panel API over a real agent connection, including a lost permission, the exclusion of secrets and the audit. The PowerShell 7 test runs where it is installed, which includes CI on both systems. The trial on an installed agent is part of the [final verification](vegso-ellenorzes.md#english).
