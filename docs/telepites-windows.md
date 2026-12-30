# Szerver telepítése Windowsra / Installing the server on Windows

[English](#english)

## Magyar

2026. december 30. · MIDAS-076 · SEC-06

A `midas-server-setup.exe` egy gépre teszi fel a MIDAS-szervert, a PostgreSQL 18-at és az eturnal TURN-relét. Támogatott rendszerek: Windows Server 2022 és 2025, x64-en. A beállítás parancsai és a kitöltendő fájl ugyanaz, mint [Linuxon](telepites-linux.md).

> Kiadott telepítő még nincs. Az [aláírás](kodalairas.md) lépései készen állnak, a kiadói tanúsítvány még hiányzik. Addig a [forrásból](../server/packaging/README.md) építhető.

### Előkészítés

A [DNS-nevek, a tanúsítvány és a portok](telepites-linux.md#előkészítés) feltételei azonosak. A gépen ne fusson más a 443-as és az adatbázis portján (5432); az utóbbi a `[database] port` beállítással változtatható.

### Telepítés

Rendszergazdai PowerShellben:

```powershell
.\midas-server-setup.exe /quiet /norestart /log setup.log
Copy-Item "$env:ProgramFiles\MIDAS\Server\setup.example.toml" C:\midas-setup.toml
& "$env:ProgramFiles\MIDAS\Server\midas-setup.exe" install --config C:\midas-setup.toml
```

A telepítő ablakos módban is indítható. A második lépés után töltsd ki a mintát; a Windows-útvonalakat aposztróf közé írd, például `cert = 'C:\tls\fullchain.pem'`. A harmadik parancs a végén **egyszer használható hivatkozást** ír ki az első adminisztrátornak.

A `midas-setup install` ellenőrzi a tanúsítványt, létrehozza a kulcsokat és az adatbázist, feltelepíti és beállítja a relét, engedélyezi a szükséges portokat a Windows tűzfalán, majd elindítja a szolgáltatásokat. Megismételhető; a meglévő kulcsokat és adatokat megtartja.

### Szolgáltatások és jogok

| Szolgáltatás | Fiók | Feladat |
| --- | --- | --- |
| `MidasServer` | `NT SERVICE\MidasServer` | webpanel, API és agentek |
| `MidasPostgres` | `NT SERVICE\MidasPostgres` | adatbázis, csak a gépen belül érhető el |
| `eturnal_<verzió>` | saját virtuális fiók | relé, ha van `[relay]` beállítás |

Mindhárom saját, jelszó nélküli virtuális fiókkal fut, rendszerjog nélkül. Az eturnal telepítője rendszerfiókot és közismert belső jelszót (Erlang-sütit) adna a relének; a MIDAS mindkettőt azonnal lecseréli, a jelszót véletlenre. Az `eturnalctl` ezért csak a relé fiókjával működik. A titkokat csak a SYSTEM, a rendszergazdák és az a szolgáltatás olvashatja, amelyiknek kell; az adatbázis rendszergazdai és migrációs jelszavát a szerver fiókja sem.

| Hely | Tartalom |
| --- | --- |
| `%ProgramFiles%\MIDAS\` | a szerver, a panel és a PostgreSQL programjai |
| `%ProgramData%\MIDAS\server\` | beállítások, `secrets\`, `backups\`, csomagtár és napló (`data\logs\server.log`, legfeljebb 6 × 10 MB) |
| `%ProgramData%\MIDAS\postgres\18\` | az adatbázis |
| `%ProgramFiles%\eturnal\`, `%ProgramData%\MIDAS\relay\` | a relé és a saját adatai |

**A `%ProgramData%\MIDAS\server` elvesztése az összes agent újbóli beiratkozását jelenti.** Állíts be [rendszeres mentést](mentes.md). A program eltávolítása az adatokat a helyükön hagyja.

### Frissítés

Futtasd az új `midas-server-setup.exe` fájlt. A telepítő leállítja a szolgáltatásokat, lecseréli a programokat a PostgreSQL és a relé új kiadásával együtt, menti az adatbázist, alkalmazza a változásokat, majd elindítja és ellenőrzi a szervert.

Ha az adatbázis nem frissíthető, egyetlen változás sem marad érvényben, és a Windows Installer a korábbi programokat állítja vissza. A PostgreSQL 18-on belüli kiadások cserélhetők így; új főverzióhoz külön átállás kell.

### Ellenőrzés és tanúsítványcsere

```powershell
midas-setup check
midas-setup check --mail admin@example.com
midas-setup certificate --cert C:\tls\fullchain.pem --key C:\tls\privkey.pem
```

A `midas-setup` a telepítés után megnyitott új ablakban útvonal nélkül is elérhető.

### Mit tartalmaz a telepítő?

- A PostgreSQL 18-at az EDB zip-csomagjából, amelyet a PostgreSQL projekt más telepítőkbe építéshez ajánl.
- Az eturnal saját telepítőjét. Egyik fájlt sem írja alá a kiadója, ezért a csomag csak a rögzített SHA-256 összegű változatot fogadja el.
- A Microsoft Visual C++ futtatókörnyezetet, amely a PostgreSQL-hez és az eturnalhoz kell. A MIDAS saját programjai nem igénylik.

### Mit igazol a CI?

Minden változásnál, Windows Server 2022-n és 2025-ön: telepítés; hibás tanúsítvány elutasítása; beállítás kétszer egymás után; a szolgáltatások fiókja és a titkok jogai; leállítás és újraindítás; frissítés új migrációval, a PostgreSQL és a relé újabb kiadásával, mentéssel; elrontott frissítés, amely után a korábbi verzió magától visszatér; eltávolítás az adatok megtartásával; [visszaállítás](mentes.md#mit-igazol-a-ci) a kiürített gépen.

Nem része: a gép valódi újraindítása, teljesen tiszta rendszer (a CI gépein sok előre telepített program van), Let's Encrypt valódi névvel és nyilvános relé. Ezek a [végső ellenőrzésben](vegso-ellenorzes.md) vannak.

## English

December 30, 2026 · MIDAS-076 · SEC-06

`midas-server-setup.exe` puts the MIDAS server, PostgreSQL 18 and the eturnal TURN relay on one machine. Supported systems: Windows Server 2022 and 2025 on x64. The setup commands and the file to fill in are the same as [on Linux](telepites-linux.md#english).

> There is no released installer yet. The steps for [signing](kodalairas.md#english) are ready, the publisher’s certificate is still missing. Until then it can be built [from the source](../server/packaging/README.md#english).

### Preparation

The requirements for [DNS names, the certificate and ports](telepites-linux.md#preparation) are the same. Nothing else may use port 443 and the database's port (5432) on the machine; the latter can be changed with `[database] port`.

### Installation

In an administrator's PowerShell:

```powershell
.\midas-server-setup.exe /quiet /norestart /log setup.log
Copy-Item "$env:ProgramFiles\MIDAS\Server\setup.example.toml" C:\midas-setup.toml
& "$env:ProgramFiles\MIDAS\Server\midas-setup.exe" install --config C:\midas-setup.toml
```

The setup can also be started with its window. Fill in the sample after the second step; put Windows paths between apostrophes, such as `cert = 'C:\tls\fullchain.pem'`. The third command ends by printing a **single-use link** for the first administrator.

`midas-setup install` checks the certificate, creates the keys and the database, installs and configures the relay, allows the ports it needs in Windows Firewall, then starts the services. It can be repeated and keeps existing keys and data.

### Services and rights

| Service | Account | Purpose |
| --- | --- | --- |
| `MidasServer` | `NT SERVICE\MidasServer` | web panel, API and agents |
| `MidasPostgres` | `NT SERVICE\MidasPostgres` | database, reachable only from the machine itself |
| `eturnal_<version>` | a virtual account of its own | relay, when `[relay]` is set |

Each of them runs under its own virtual account without a password and without the rights of the system. The installer of eturnal would give the relay the system account and a well-known internal password (Erlang cookie); MIDAS replaces both at once, the password with a random one. `eturnalctl` therefore works only under the relay's account. Secrets can be read only by SYSTEM, the administrators and the service that needs them; the administrator's and the migration password of the database not even by the server's account.

| Place | Contents |
| --- | --- |
| `%ProgramFiles%\MIDAS\` | the programs of the server, the panel and PostgreSQL |
| `%ProgramData%\MIDAS\server\` | settings, `secrets\`, `backups\`, the package library and the log (`data\logs\server.log`, at most 6 × 10 MB) |
| `%ProgramData%\MIDAS\postgres\18\` | the database |
| `%ProgramFiles%\eturnal\`, `%ProgramData%\MIDAS\relay\` | the relay and its own data |

**Losing `%ProgramData%\MIDAS\server` means enrolling every agent again.** Set up [regular backups](mentes.md#english). Removing the program leaves the data in place.

### Upgrade

Run the new `midas-server-setup.exe`. It stops the services, replaces the programs together with the new releases of PostgreSQL and the relay, backs up the database, applies the changes, then starts and checks the server.

When the database cannot be updated, none of the changes stays, and Windows Installer puts the previous programs back. Releases within PostgreSQL 18 can be replaced this way; a new major version needs a separate migration.

### Checking and replacing the certificate

```powershell
midas-setup check
midas-setup check --mail admin@example.com
midas-setup certificate --cert C:\tls\fullchain.pem --key C:\tls\privkey.pem
```

In a window opened after the installation `midas-setup` can be reached without its path.

### What is in the installer?

- PostgreSQL 18 from EDB's zip archive, which the PostgreSQL project offers for including it in other installers.
- The installer of eturnal. Neither file is signed by its publisher, so the package accepts only the version with the pinned SHA-256 checksum.
- The Microsoft Visual C++ runtime, which PostgreSQL and eturnal need. The programs of MIDAS do not.

### What does CI verify?

For every change, on Windows Server 2022 and 2025: installation; a wrong certificate is refused; setup twice in a row; the accounts of the services and the rights on secrets; stopping and starting; an upgrade with a new migration, newer releases of PostgreSQL and the relay, and a backup; a failed upgrade after which the previous version returns by itself; removal that keeps the data; [restoring](mentes.md#what-does-ci-verify) on the emptied machine.

Not covered: a real restart of the machine, a completely clean system (the CI machines have many programs preinstalled), Let's Encrypt with a real name and a public relay. They are in the [final verification](vegso-ellenorzes.md#english).
