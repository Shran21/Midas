# Szerver telepítése Linuxra / Installing the server on Linux

[English](#english)

## Magyar

2026. december 30. · MIDAS-075 · SEC-06

A telepítő egy gépre teszi fel a MIDAS-szervert, a PostgreSQL 18-at és az eturnal TURN-relét. Támogatott rendszerek: Debian 12 és 13, Ubuntu 24.04 és 26.04, Rocky Linux 9 és 10, x86_64-en.

> A MIDAS csomagtárolója még nincs közzétéve. A tároló címe és az aláírókulcs ujjlenyomata az első kiadással jelenik meg; addig a csomagok a [forrásból](../server/packaging/README.md) készíthetők el.

### Előkészítés

- **Két DNS-név:** a webpanelé és az agenteké; lehet ugyanaz. A webpanel neve később nem változtatható, mert a passkey-ek hozzá kötődnek.
- **Tanúsítvány**, amely mindkét nevet lefedi: saját PEM-fájlok, vagy Let's Encrypt. Az utóbbihoz mindkét névnek erre a gépre kell mutatnia, a 443-as porton.
- **Portok:** TCP 443 (panel), TCP 8444 (agentek), a reléhez UDP és TCP 3478, valamint UDP 49152–65535. Az adatbázis csak a gépen belül érhető el.

### Telepítés

```bash
sudo sh install-server.sh --repository <a tároló címe> --fingerprint <a kulcs ujjlenyomata>
sudo cp /usr/share/midas/setup.example.toml /root/midas-setup.toml
sudo midas-setup install --config /root/midas-setup.toml
```

Az első parancs felveszi a MIDAS, a PostgreSQL és az eturnal tárolóját. Mindhárom kulcsot letöltés után az ujjlenyomatával veti össze, és eltérésnél leáll. A MIDAS ujjlenyomatát a kiadás oldaláról, ne a tárolóból vedd. A csomagkezelő ezután minden indexet és csomagot aláírással ellenőriz. A PostgreSQL mindig a PostgreSQL projekt saját csomagjából kerül fel, akkor is, ha a rendszer is kínál 18-as verziót.

A második lépésben töltsd ki a mintát. A harmadik a beállítást végzi el, és a végén **egyszer használható hivatkozást** ír ki az első adminisztrátornak. A hivatkozás 30 percig él; újat a `sudo midas-setup` ad, amíg nincs adminisztrátor.

Mit csinál a `midas-setup install`?

1. Ellenőrzi a tanúsítványt: a kulcs hozzá tartozik-e, lefedi-e a neveket, érvényes-e, és megbízható gyökérhez vezet-e. Hiba esetén semmihez sem nyúl tovább.
2. Létrehozza a kulcsokat: az agent-CA-t, a titkosítási kulcsot, a relé titkát és két adatbázisjelszót.
3. Elindítja a PostgreSQL-t, és létrehozza a `midas` adatbázist két külön fiókkal. A szerver fiókja nem módosíthatja a sémát, és nem kerülheti meg az ügyfelek szétválasztását.
4. Beállítja az eturnalt. A korábbi beállítását `/etc/eturnal.yml.before-midas` néven megőrzi.
5. Elindítja a szolgáltatást, és megnézi, hogy a panel a saját nevén, ellenőrzött tanúsítvánnyal válaszol-e.

A parancs megismételhető: a meglévő kulcsokat és adatokat megtartja. Így lehet a beállításokat később módosítani is.

### Ami a gépre kerül

| Hely | Tartalom |
| --- | --- |
| `/etc/midas/setup.toml` | a kitöltött beállítások másolata |
| `/etc/midas/server.env` | ebből készült szolgáltatásbeállítás; minden frissítés újraírja |
| `/etc/midas/extra.env` | saját kiegészítés, a telepítő nem nyúl hozzá |
| `/etc/midas/secrets/` | kulcsok és jelszavak; csak a root, illetve a szolgáltatás fiókja olvassa |
| `/etc/midas/agent-ca.pem` | az agentek tanúsítványainak kiállítója |
| `/var/lib/midas/` | csomagtár és a Let's Encrypt tanúsítványa |
| `/var/backups/midas/` | a frissítés előtti három legutóbbi adatbázismentés |

**Az `/etc/midas` elvesztése az összes agent újbóli beiratkozását jelenti.** Mentsd a gépen kívülre, titkosítva. A frissítés előtti mentés ugyanazon a gépen marad, ezért nem helyettesíti a [rendszeres mentést](mentes.md).

### Frissítés

A rendszer szokásos frissítése (`apt upgrade`, `dnf upgrade`) elvégzi. A csomag leállítja a szolgáltatást, menti az adatbázist, alkalmazza a változásokat, majd elindítja és ellenőrzi a szervert. Az agentek maguktól visszakapcsolódnak.

Az adatbázis változásai egyetlen tranzakcióban futnak: vagy mind érvényes lesz, vagy egyik sem. Hiba esetén a szolgáltatás állva marad, hogy a régi adatbázison ne induljon el az új program. Ilyenkor a korábbi csomag visszatehető:

```bash
sudo apt install --allow-downgrades midas-server=<korábbi verzió>
sudo dnf downgrade midas-server-<korábbi verzió>
```

Sikeres frissítés után a korábbi program már nem indul el az újabb adatbázison; ezt felismeri és megmondja. A visszalépéshez ekkor a mentést kell visszaállítani.

### Ellenőrzés és tanúsítványcsere

```bash
sudo midas-setup check
sudo midas-setup check --mail admin@example.com
sudo midas-setup certificate --cert fullchain.pem --key privkey.pem
```

Az első megnézi az adatbázist, a panelt, az agentek kapuját, a neveket, a relét, a levelezést és az [audit külső példányait](audit.md#külső-ellenőrzőpontok). A második próbalevelet is küld. A harmadik lecseréli a saját tanúsítványt; a hibásat el sem fogadja. Let's Encrypt esetén a megújítás magától történik.

### Mit igazol a CI?

Minden változásnál mind a hat rendszeren, saját systemd-vel futó konténerben végigmegy: rossz ujjlenyomat és meghamisított csomag elutasítása; telepítés aláírt próbatárolóból; hibás tanúsítvány elutasítása; beállítás kétszer egymás után; jogosultságok; a gép újraindítása; frissítés új migrációval és mentéssel; frissítés hibás migrációval, majd visszalépés; [visszaállítás](mentes.md#mit-igazol-a-ci) egy második gépen. A PostgreSQL és az eturnal a saját, valódi tárolójából érkezik.

Nem része: SELinux és tűzfal valódi Rocky Linuxon, Let's Encrypt valódi névvel, nyilvános relé, és a telepítés valódi gépen. Ezek a [végső ellenőrzésben](vegso-ellenorzes.md) vannak.

### Határok

- Az adatbázis ugyanazon a gépen fut; külön adatbázisgép nem állítható be a telepítővel.
- Az agentek a szerver tanúsítványának gyökerét a saját beállításukból (`server_ca`) ismerik meg; a telepítő ezt nem osztja szét.
- A relé TLS-portja (443, külön IP-címen) kézzel kapcsolható be az `/etc/eturnal.yml` fájlban; a `midas-setup install` ezt a fájlt újraírja.

## English

December 30, 2026 · MIDAS-075 · SEC-06

The installer puts the MIDAS server, PostgreSQL 18 and the eturnal TURN relay on one machine. Supported systems: Debian 12 and 13, Ubuntu 24.04 and 26.04, Rocky Linux 9 and 10, on x86_64.

> The MIDAS package repository is not published yet. Its address and the fingerprint of its signing key come with the first release; until then the packages can be made [from the source](../server/packaging/README.md#english).

### Preparation

- **Two DNS names:** one for the web panel and one for the agents; they may be the same. The panel's name cannot be changed later, because passkeys are bound to it.
- **A certificate** covering both names: your own PEM files, or Let's Encrypt. For the latter both names have to lead to this machine on port 443.
- **Ports:** TCP 443 (panel), TCP 8444 (agents), and for the relay UDP and TCP 3478 and UDP 49152–65535. The database can be reached only from the machine itself.

### Installation

```bash
sudo sh install-server.sh --repository <address of the repository> --fingerprint <fingerprint of its key>
sudo cp /usr/share/midas/setup.example.toml /root/midas-setup.toml
sudo midas-setup install --config /root/midas-setup.toml
```

The first command adds the repositories of MIDAS, PostgreSQL and eturnal. It compares each downloaded key with its fingerprint and stops when they differ. Take the MIDAS fingerprint from the release page, not from the repository. From then on the package manager verifies the signature of every index and package. PostgreSQL always comes from the PostgreSQL project's own packages, even when the system offers a version 18 too.

Fill in the sample in the second step. The third one does the setup and ends by printing a **single-use link** for the first administrator. The link lives for 30 minutes; `sudo midas-setup` issues a new one while there is no administrator.

What does `midas-setup install` do?

1. It checks the certificate: whether the key belongs to it, it covers the names, is valid and leads to a trusted root. After a mistake it touches nothing else.
2. It creates the keys: the agent CA, the encryption key, the relay's secret and two database passwords.
3. It starts PostgreSQL and creates the `midas` database with two separate accounts. The server's account can neither change the schema nor get around the separation of customers.
4. It configures eturnal and keeps the previous configuration as `/etc/eturnal.yml.before-midas`.
5. It starts the service and sees whether the panel answers under its own name with a verified certificate.

The command can be repeated: it keeps existing keys and data. This is also how settings are changed later.

### What ends up on the machine

| Place | Contents |
| --- | --- |
| `/etc/midas/setup.toml` | a copy of the settings you filled in |
| `/etc/midas/server.env` | the service's configuration made from them; every upgrade rewrites it |
| `/etc/midas/extra.env` | your own additions, which the installer leaves alone |
| `/etc/midas/secrets/` | keys and passwords, readable only by root or the service's account |
| `/etc/midas/agent-ca.pem` | the issuer of the agents' certificates |
| `/var/lib/midas/` | the package library and the Let's Encrypt certificate |
| `/var/backups/midas/` | the last three database backups made before upgrades |

**Losing `/etc/midas` means enrolling every agent again.** Keep an encrypted copy off the machine. The backup made before an upgrade stays on the same machine, so it does not replace [regular backups](mentes.md#english).

### Upgrade

The system's usual upgrade (`apt upgrade`, `dnf upgrade`) does it. The package stops the service, backs up the database, applies the changes, then starts and checks the server. Agents reconnect by themselves.

Changes of the database run in a single transaction: either all of them take effect or none. After a failure the service stays stopped, so that the new program does not run on the old database. The previous package can then be put back:

```bash
sudo apt install --allow-downgrades midas-server=<previous version>
sudo dnf downgrade midas-server-<previous version>
```

After a successful upgrade the previous program no longer starts on the newer database; it notices this and says so. Going back then needs the backup to be restored.

### Checking and replacing the certificate

```bash
sudo midas-setup check
sudo midas-setup check --mail admin@example.com
sudo midas-setup certificate --cert fullchain.pem --key privkey.pem
```

The first one looks at the database, the panel, the agents' listener, the names, the relay, the mail server and the [outside copies of the audit](audit.md#external-checkpoints). The second also sends a test message. The third replaces your own certificate and refuses a faulty one. With Let's Encrypt the renewal happens by itself.

### What does CI verify?

For every change, on all six systems, in containers with their own systemd: a wrong fingerprint and a tampered package are refused; installation from a signed trial repository; a wrong certificate is refused; setup twice in a row; file permissions; a restart of the machine; an upgrade with a new migration and a backup; an upgrade with a failing migration, then going back; [restoring](mentes.md#what-does-ci-verify) on a second machine. PostgreSQL and eturnal come from their own, real repositories.

Not covered: SELinux and the firewall on a real Rocky Linux, Let's Encrypt with a real name, a public relay, and installation on a real machine. They are in the [final verification](vegso-ellenorzes.md#english).

### Limits

- The database runs on the same machine; the installer cannot set up a separate database machine.
- Agents know the root of the server's certificate from their own configuration (`server_ca`); the installer does not distribute it.
- The relay's TLS port (443, on its own IP address) can be turned on by hand in `/etc/eturnal.yml`; `midas-setup install` rewrites that file.
