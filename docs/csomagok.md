# Telepítőcsomagok / Installer packages

[English](#english)

## Magyar

2026. december 30. · MIDAS-067 · SEC-03

Az ügyfél saját MSI- és EXE-telepítői a csomagtárba kerülnek, és jóváhagyás után a kiválasztott gépcsoporton települnek.

### Csomagtár

- A csomagtárat a szerver üzemeltetője kapcsolja be a `--package-dir` (`MIDAS_PACKAGE_DIR`) beállítással. A mappának léteznie kell, és Linuxon csak a szerver fiókja férhet hozzá. Egy fájl alapból legfeljebb 2 GiB (`--package-max-mib`), egy ügyfél összes fájlja legfeljebb 20 GiB (`--package-total-mib`).
- A mappát a [napi mentés](mentes.md) tartalmazza, a frissítés előtti adatbázismentés nem.
- Feltöltés és archiválás: `package.manage`, az ügyfél egészére, friss passkeyjel. Az alapszerepkörök közül csak az adminisztrátoré. A fájl részletekben megy fel, rövid hálózati hiba után folytatódik. A befejezetlen feltöltés egy nap után törölhetővé válik, a következő feltöltés takarítja el.
- A feltöltött csomag nem módosítható. A fájlt a SHA-256 ujjlenyomata azonosítja, a csomag azonosítója pedig a teljes leírásából készül: ujjlenyomat, elvárt aláíró, argumentumok, kilépési kódok és felismerés.
- Archiváláskor a jóváhagyások megszűnnek, és a fájl törlődik, ha más csomag nem használja. A már telepített program a gépeken marad.

### Leírás

| Adat | MSI | EXE |
| --- | --- | --- |
| Argumentumok | csak `NAGYBETŰS_NÉV=érték` tulajdonság; a néma telepítés automatikus | a telepítő saját kapcsolói, a néma módot itt kell megadni |
| Felismerés | a fájlból kiolvasott termékkód | név és verzió a telepített programok listájában, pontos egyezéssel |
| Sikeres kilépési kód | 0, 3010, 1641 és a megadottak | ugyanaz |

Jelszó vagy más titok nem kerülhet az argumentumok közé, mert azokat a rendszer tárolja és megjeleníti.

### Bekapcsolás és telepítés a gépen

- Alapból ki van kapcsolva. A gép rendszergazdája az agent `config.json` fájljában a `packages` értékét `true`-ra állítja. Csak Windowson működik.
- A jóváhagyás, a karbantartási ablak, a várakozás és az újraindítás ugyanaz, mint a [frissítéseknél](frissitesek.md); a jóváhagyáshoz `updates.manage` kell.
- A gép a fájlt a saját tanúsítványával védett kapcsolatán tölti le, és csak azt kapja meg, ami jóvá van hagyva neki. A megszakadt letöltés folytatódik.
- Futtatás előtt az agent ellenőrzi az ujjlenyomatot és a digitális aláírást: a Windowsnak meg kell bíznia benne, és az aláírónak pontosan a megadottnak kell lennie. Eltérésnél a telepítő nem indul el. Aláíratlan fájl csak akkor fut, ha a feltöltő ezt kifejezetten engedélyezte.
- A telepítő a szolgáltatás fiókjával, teljes rendszerjoggal fut, legfeljebb két óráig, aztán törlődik a gépről.
- Siker csak akkor, ha a felismerés utána megtalálja a programot. A kilépési kód mindig látszik az eszközoldalon.

| Kilépési kód | Jelentés |
| --- | --- |
| 0 | sikeres |
| 3010, 1641 | sikeres, újraindítás kell |
| 1618 | másik telepítés futott; egy óra múlva újra próbálja |
| egyéb | sikertelen, ha a csomag nem jelöli sikeresnek; egy nap múlva újra próbálja |

### API

| Végpont | Művelet |
| --- | --- |
| `GET`, `POST /api/tenants/{id}/packages` | lista, új feltöltés |
| `PUT …/packages/{csomag}/parts/{n}` | 8 MiB-os részlet |
| `POST …/packages/{csomag}` | feltöltés lezárása és ellenőrzése |
| `DELETE …/packages/{csomag}` | archiválás, illetve félbemaradt feltöltés eldobása |

A jóváhagyás a [frissítések API-ja](frissitesek.md#api), a csomag `update_id` azonosítójával és 0 verzióval. Auditesemények: `package.add`, `package.archive`, valamint a frissítések eseményei.

### Ellenőrzés

Az adatbázisos teszt részletekben tölt fel fájlt, valódi MSI-adatbázisból olvas termékkódot, a gép saját kapcsolatán tölt le, és ellenőrzi a kilépési kódot, az igazolást és az archivált csomag elérhetetlenségét. A Windows-tesztek valódi folyamatokkal vizsgálják a kilépési kódokat, az időkorlátot és az aláíratlan fájl elutasítását. Valódi telepítő futtatása a [végső ellenőrzés](vegso-ellenorzes.md) része.

## English

December 30, 2026 · MIDAS-067 · SEC-03

The customer's own MSI and EXE installers go into the package library, and are installed on the chosen group of devices once approved.

### Package library

- The server's operator turns the library on with `--package-dir` (`MIDAS_PACKAGE_DIR`). The directory must exist, and on Linux only the server's account may have access. By default one file is at most 2 GiB (`--package-max-mib`) and all files of one customer at most 20 GiB (`--package-total-mib`).
- The [daily backup](mentes.md#english) includes the directory; the database backup made before an upgrade does not.
- Uploading and archiving: `package.manage` for the whole customer, with a fresh passkey. Of the built-in roles only the administrator has it. A file is sent in parts and goes on after a short network failure. An unfinished upload may be removed after a day; the next upload cleans it up.
- An uploaded package never changes. Its SHA-256 digest identifies the file, and the package's id is made from its whole description: digest, expected signer, arguments, exit codes and detection.
- Archiving ends the approvals and removes the file when no other package uses it. A program that is already installed stays on the devices.

### Description

| Item | MSI | EXE |
| --- | --- | --- |
| Arguments | only `UPPERCASE_NAME=value` properties; it installs silently by itself | the installer's own switches, with its silent mode given here |
| Detection | the product code read from the file | name and version in the list of installed programs, matching exactly |
| Successful exit codes | 0, 3010, 1641 and those given | the same |

No password or other secret may be among the arguments, because the system stores and shows them.

### Turning it on, and installing on a device

- Off by default. An administrator of the device sets `packages` to `true` in the agent's `config.json`. It works on Windows only.
- Approval, the maintenance window, waiting and restarts are the same as for [updates](frissitesek.md#english); approving needs `updates.manage`.
- The device downloads the file over its own connection, protected with its certificate, and gets only what is approved for it. A broken download goes on.
- Before running it the agent checks the digest and the digital signature: Windows has to trust it, and the signer has to be exactly the one given. Otherwise the installer does not start. An unsigned file runs only when whoever uploaded it expressly allowed that.
- The installer runs with the service's account, that is with full system rights, for at most two hours, and is then removed from the device.
- It succeeds only when detection finds the program afterwards. The exit code is always shown on the device page.

| Exit code | Meaning |
| --- | --- |
| 0 | successful |
| 3010, 1641 | successful, needs a restart |
| 1618 | another installation was running; it is tried again in an hour |
| other | failed, unless the package names it as successful; it is tried again in a day |

### API

| Endpoint | Operation |
| --- | --- |
| `GET`, `POST /api/tenants/{id}/packages` | list, new upload |
| `PUT …/packages/{package}/parts/{n}` | a part of 8 MiB |
| `POST …/packages/{package}` | finish and check the upload |
| `DELETE …/packages/{package}` | archive, or discard an unfinished upload |

Approval is the [updates API](frissitesek.md#api-1) with the package's `update_id` and revision 0. Audit events: `package.add`, `package.archive`, and those of updates.

### Verification

The database test uploads a file in parts, reads the product code from a real MSI database, downloads over the device's own connection, and checks the exit code, the confirmation and that an archived package is out of reach. The Windows tests check exit codes, the time limit and the refusal of an unsigned file with real processes. Running a real installer is part of the [final verification](vegso-ellenorzes.md#english).
