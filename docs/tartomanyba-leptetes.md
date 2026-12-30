# Tartományba léptetés / Joining a domain

[Magyar](#magyar) | [English](#english)

## Magyar

2026. december 30. · MIDAS-071, MIDAS-072, MIDAS-073 · AD-01, AD-05, AD-06, AD-07, SEC-03, SERVER-04

Egy Windows-gép beléptetése előtt az eszközoldal **Tartomány** füle ellenőrzi a célgépet és a címtárat. Az ellenőrzés semmit nem változtat meg, sem a gépen, sem a címtárban. Akadálytalan ellenőrzés után a gép beléptetése ugyanitt készíthető elő; a tagság a következő újraindításkor lép életbe. Utána a gép maga igazolja, hogy tag lett-e. Linuxos gép beléptetése külön, későbbi terv.

### Előkészítés

1. **Connector.** A Felderítés és regisztráció nézetben ki kell jelölni az ügyfél egy gépét, amely titkosított kapcsolaton olvassa a címtárat ([címtár-connector](cimtar-connector.md)). A megadott OU-k egyben azt is behatárolják, hová léptethető be gép.
2. **Beléptető fiók.** A connector gépén, az agent adatmappájában (Windowson `%ProgramData%\MIDAS\agent`, Linuxon `/var/lib/midas-agent`) egy `domain-join.json` fájl tartalmazza: `{"user": "…", "password": "…"}`. Ez külön fiók, nem a felderítés csak olvasó fiókja. Csak annyi jogot kapjon, hogy a kijelölt OU-kban számítógépet hozhasson létre; Domain Admin nem kell. A fiók a connector gépén marad, a szerverre nem kerül.
3. **Célgép.** A gép rendszergazdája az agent beállításfájljában engedélyezi (`"domain_join": true`). Alapból ki van kapcsolva.

Mindkét gépen újra kell indítani az agentet a változás után.

### Ellenőrzés

A kezelőnek `domain.join` jog kell a célgépre, és friss passkey. A felderítési jog (`directory.discover`) ehhez nem elég. A kezelő kiválasztja az OU-t és a gép tartománybeli nevét. A név legfeljebb 15 betű, szám vagy kötőjel, és nem állhat csak számokból.

| Tétel | Akadály | Figyelmeztetés |
| --- | --- | --- |
| Célgép, connector | nem érhető el, nincs engedélyezve, foglalt | |
| Windows-kiadás | Home kiadás | |
| Jelenlegi tagság | már tag, vagy másik tartomány tagja | |
| DNS | a gép nem talál tartományvezérlőt | |
| Hálózat | a 88-as, 389-es vagy 445-ös port nem érhető el | |
| Óra | 5 percnél nagyobb eltérés | 1 percnél nagyobb, vagy nem mérhető |
| Függő újraindítás | | a gép újraindításra vár |
| Gépnév | | a beléptetés átnevezéssel jár |
| Szervezeti egység | nem található, vagy a címtár nem érhető el | |
| Jog | a beléptető fiók ott nem hozhat létre számítógépet | |
| Számítógépfiók | a név a tartomány más részén foglalt | ugyanebben az OU-ban már van ilyen fiók |

A gép akkor léptethető be, ha nincs akadály. A jogot maga a címtár számolja ki a beléptető fiókra (`allowedChildClassesEffective`), ezért nem kell próbafiókot létrehozni. Másik tartomány tagját a rendszer nem lépteti ki és nem próbálja átléptetni. Meglévő számítógépfiókot a Windows csak a létrehozójának vagy külön szabályzattal enged újra használni.

Az eredmény az oldalon marad a készítőjével és az idejével együtt. A napló (`domain.check`) rögzíti a célgépet, a connectort, a tartományt, az OU-t, a nevet és az akadályokat.

### Beléptetés előkészítése

A **Beléptetés előkészítése** gomb 15 percnél nem régebbi, akadály nélküli ellenőrzés után használható. `domain.join` jog, friss passkey és külön megerősítés kell hozzá. A connectornak Windows-gépen kell futnia, és el kell érnie egy írható tartományvezérlőt; linuxos connector csak ellenőrizni tud.

1. A célgép agentje egyszer használatos kulcsot készít. A titkos fele csak a memóriájában van.
2. A connector a beléptető fiókkal létrehozza a számítógépfiókot a választott OU-ban. A Windows ehhez egy csomagot ad, amely a gépfiók jelszavát is tartalmazza. A connector a csomagot a célgép kulcsához titkosítja; nyíltan sem lemezre, sem parancssorba nem kerül.
3. A szerver a titkosított csomagot továbbítja. A tárolt példányt nem tudja elolvasni, mert a kulcs titkos felét nem kapja meg.
4. A célgép kibontja és átadja a Windowsnak. A tagság és az új gépnév a következő újraindításkor lép életbe.

Mindkét gép külön aláírt, egyszer használható, legfeljebb 30 másodpercig érvényes engedélyt kap. Ez a célgépet, a tartományt, az OU-t, a nevet és a kulcsot vagy a csomag ujjlenyomatát is rögzíti. A szerver mindkét engedély előtt újra ellenőrzi a kérő kezelő jogát.

**A tárolt csomag élettartama.** Ha a célgép éppen nem érhető el, a csomag legfeljebb egy órán át várja. A szerver törli, amint a gép átvette, elutasította, a kezelő visszavonta, vagy lejárt az idő. Ha a célgép agentje közben újraindul, a kulcsa elvész, és a csomag már nem nyitható meg; ilyenkor új beléptetés kell.

**Meglévő számítógépfiók.** Csak akkor használható újra, ha a kezelő külön bejelöli. A Windows ezt is csak a fiók tulajdonosának vagy tartományi rendszergazdának engedi. Ha a fiókot egy másik gép használja, az elveszíti a tartományi kapcsolatát.

**Bizonytalan kimenetel.** Ha a kapcsolat a fiók létrehozása közben szakad meg, a beléptetés sikertelen, és a rendszer nem ismétli meg, mert a fiók már létrejöhetett. A célgép az átvétel előtt tartósan feljegyzi a beléptetést, és ugyanazt kétszer nem kezdi el. A MIDAS címtárbeli fiókot nem töröl: a félbemaradt vagy visszavont beléptetés fiókját a címtárban kell rendezni.

### Újraindítás és igazolás

A MIDAS a beléptetés miatt nem indít újra gépet magától. Az **Újraindítás tervezése** gomb az [újraindítás](karbantartas.md) oldalára visz: ott a kezelő hagyja jóvá, a karbantartási ablak és a bejelentkezett felhasználó figyelmeztetése szerint. Más módon végzett újraindítás is megfelel.

Az elérhető gépet a szerver percenként megkérdezi. A válasz csak akkor számít, ha a gép a csomag átvétele óta valóban újraindult; ezt a működési ideje mutatja. A gép ugyanazzal a tanúsítvánnyal jelentkezik, mint előtte, ezért továbbra is ugyanahhoz az ügyfélhez és eszközhöz tartozik.

| A gép válasza | Eredmény |
| --- | --- |
| a kért tartomány tagja, a kért néven, és a tartományvezérlő elfogadja a fiókját | **igazolt tag** |
| tag, de a tartományvezérlő még nem fogadta el | fél óráig percenként újra megkérdezzük, utána sikertelen |
| nem tag, másik tartomány tagja, vagy más a neve | sikertelen, az okával |
| nem jelentkezik | nyitva marad, amíg a gép vissza nem tér |

A bizalmi kapcsolatot a gép a saját biztonságos csatornáján, a tartományvezérlővel ellenőrzi (`I_NetLogonControl2`, mint az `nltest /sc_verify`). A kérdés semmit nem változtat meg. Siker után a gép frissíti a leltárát, így a címtárban felderített gép **Kezelt** állapotú lesz. Az eszköz neve a MIDAS-ban nem változik meg.

Ha az átvétel a célgépen szakadt meg, az állapot **bizonytalan**. Ilyenkor új beléptetés nem indítható: a következő újraindítás után a gép megmondja, tag lett-e, és csak ezután dönthet a kezelő a folytatásról. Az igazolást a napló külön rögzíti (`domain.join_verify`).

### Kiszivárgás

Ha felmerül, hogy egy kibontott csomag illetéktelenhez került, a MIDAS határideje nem véd: a számítógépfiókot a címtárban alaphelyzetbe kell állítani vagy törölni kell. A titkosítás a tárolt és továbbított csomagot védi. A célgép kulcsát a connector a szervertől kapja, ezért egy teljesen feltört szerver ellen ez a védelem önmagában nem elég; ezt a beléptető fiók szűk, OU-ra korlátozott joga fogja kordában.

A napló külön rögzíti a kérést (`domain.join_request`), a két engedélyt (`domain.join_grant`) és a befejezést (`domain.join_end`), a Windows hibakódjával együtt. A csomag tartalma nem kerül naplóba.

### API

| Végpont | Művelet |
| --- | --- |
| `GET …/devices/{eszköz}/domain-join` | tartomány, connector, a legutóbbi ellenőrzés és beléptetés |
| `POST …/domain-join/units` | a választható OU-k |
| `POST …/domain-join` | ellenőrzés |
| `POST …/domain-join/start` | beléptetés előkészítése |
| `DELETE …/domain-join/{beléptetés}` | a várakozó csomag visszavonása |

### Tesztek

Az agent tesztje titkosított próbacímtárral igazolja az OU-k felsorolását, a jogot, a foglalt nevet, a határon kívüli kérés elutasítását, és azt, hogy a connector csak bejelentkezik és keres. A Windows-teszt valódi gépen kérdezi le a kiadást, a tagságot és egy nem létező tartományt. Az adatbázisos teszt a panel végpontjától az agentig és a próbacímtárig viszi végig az ellenőrzést.

A beléptetés tesztjei kitalált géppel és címtárral vizsgálják a titkosítást, a más célra vagy más géphez szóló engedély elutasítását, az egyszeri átvételt, a megszakadást, a lejáratot, a visszavonást és az elveszett kulcsot. Az adatbázisos teszt azt is igazolja, hogy a beléptetés vége után a szerveren nem marad csomag. Az igazolás tesztje végigviszi az újraindítás előtti választ, az el nem fogadott, majd elfogadott fiókot, a tagság elmaradását és a bizonytalan állapotot. Egyik teszt sem lépteti be a futtató gépet valódi tartományba. Valódi tartománnyal végzett próba a [végső ellenőrzés](vegso-ellenorzes.md) része; tesztdomain jelenleg nincs.

## English

December 30, 2026 · MIDAS-071, MIDAS-072, MIDAS-073 · AD-01, AD-05, AD-06, AD-07, SEC-03, SERVER-04

Before a Windows device joins a domain, the **Domain** tab of the device page checks the device and the directory. The check changes nothing, neither on the device nor in the directory. After a check without an obstacle, joining the device can be prepared on the same page; the membership takes effect at the next restart. Afterwards the device itself confirms whether it has become a member. Joining a Linux device is a later, separate design.

### Preparation

1. **Connector.** In the Discovery and enrollment view one device of the customer has to be designated to read the directory over an encrypted connection ([directory connector](cimtar-connector.md#english)). The OUs given there also bound where a device can be joined.
2. **Joining account.** On the connector's device, in the agent's data folder (`%ProgramData%\MIDAS\agent` on Windows, `/var/lib/midas-agent` on Linux), a `domain-join.json` file holds it: `{"user": "…", "password": "…"}`. This is a separate account, not the one that only reads for discovery. It should have no more than the right to create computers in the chosen OUs; no Domain Admin is needed. The account stays on the connector's device and never reaches the server.
3. **Target device.** The device's administrator allows it in the agent's configuration file (`"domain_join": true`). It is off by default.

The agent has to be restarted on both devices after the change.

### The check

The operator needs the `domain.join` right on the target device and a fresh passkey. The discovery right (`directory.discover`) is not enough. The operator chooses the OU and the device's name in the domain. A name is at most 15 letters, digits or hyphens, and not digits alone.

| Item | Obstacle | Warning |
| --- | --- | --- |
| Target device, connector | not reachable, not allowed, busy | |
| Windows edition | a Home edition | |
| Current membership | already a member, or a member of another domain | |
| DNS | the device finds no domain controller | |
| Network | port 88, 389 or 445 is not reachable | |
| Clock | differs by more than 5 minutes | by more than 1 minute, or cannot be measured |
| Pending restart | | the device waits for a restart |
| Computer name | | joining also renames the device |
| Organizational unit | not found, or the directory cannot be reached | |
| Right | the joining account may not create computers there | |
| Computer account | the name is taken elsewhere in the domain | an account of the name is already in this OU |

The device can be joined when there is no obstacle. The directory itself computes the right for the joining account (`allowedChildClassesEffective`), so no trial account has to be created. A member of another domain is neither removed from it nor moved. Windows lets only its creator, or a special policy, reuse an existing computer account.

The result stays on the page with who made it and when. The audit (`domain.check`) records the target device, the connector, the domain, the OU, the name and the obstacles.

### Preparing the join

The **Prepare joining** button works after a check without an obstacle that is at most 15 minutes old. It needs the `domain.join` right, a fresh passkey and a separate confirmation. The connector has to run on Windows and reach a writable domain controller; a Linux connector can only check.

1. The target's agent makes a single-use key. Its secret half is only in the agent's memory.
2. The connector creates the computer account in the chosen OU with the joining account. Windows returns a package that also holds the computer account's password. The connector encrypts the package to the target's key; in the clear it reaches neither a disk nor a command line.
3. The server carries the encrypted package. It cannot read the stored copy, because it never gets the secret half of the key.
4. The target opens it and hands it to Windows. The membership and the new name take effect at the next restart.

Each of the two devices gets a signed, single-use grant of its own, valid for at most 30 seconds. It fixes the target, the domain, the OU, the name and the key or the package's digest. Before each grant the server checks the right of the operator who asked again.

**How long the stored package lives.** When the target cannot be reached, the package waits for it for at most an hour. The server deletes it as soon as the device has taken or refused it, an operator has withdrawn it, or the time is up. When the target's agent restarts meanwhile, its key is lost and the package can no longer be opened; a new join is needed.

**An existing computer account** is reused only when the operator ticks it separately. Windows allows even that only to the account's owner or a domain administrator. If another device uses the account, that one loses its connection to the domain.

**An uncertain outcome.** When the connection breaks while the account is being created, the join fails and is not repeated by itself, because the account may already exist. The target durably writes a join down before taking it, and never begins the same one twice. MIDAS deletes no account in the directory: the account of an unfinished or withdrawn join has to be settled there.

### Restart and confirmation

MIDAS does not restart a device by itself because of a join. The **Plan a restart** button leads to the [restart](karbantartas.md#english) page, where the operator approves it within the maintenance window and with a warning to whoever is signed in. A restart done in another way serves as well.

The server asks a reachable device every minute. The answer counts only when the device has really restarted since it took the package, which its uptime shows. The device comes back with the same certificate as before, so it still belongs to the same customer and device.

| The device's answer | Result |
| --- | --- |
| a member of the requested domain, under the requested name, and the domain controller accepts its account | **confirmed member** |
| a member, but the domain controller has not accepted it yet | asked again every minute for half an hour, then failed |
| not a member, a member of another domain, or under another name | failed, with the reason |
| does not come back | stays open until the device returns |

The device checks the trust with the domain controller over its own secure channel (`I_NetLogonControl2`, as `nltest /sc_verify` does). Asking changes nothing. After a success the device refreshes its inventory, so the computer discovered in the directory becomes **Managed**. The device's name in MIDAS does not change.

When taking the package broke on the target, the state is **uncertain**. No other join can start then: after the next restart the device tells whether it has become a member, and only then can the operator decide how to go on. The confirmation gets an audit entry of its own (`domain.join_verify`).

### Exposure

If an opened package may have reached somebody else, the deadline in MIDAS does not help: the computer account has to be reset or deleted in the directory. The encryption protects the package while it is stored and carried. The connector learns the target's key from the server, so against a fully compromised server this protection is not enough by itself; the joining account's narrow right, limited to one OU, is what contains that.

The audit records the request (`domain.join_request`), the two grants (`domain.join_grant`) and the end (`domain.join_end`) with the Windows error. The package's content is never recorded.

### API

| Endpoint | Operation |
| --- | --- |
| `GET …/devices/{device}/domain-join` | the domain, the connector, the latest check and join |
| `POST …/domain-join/units` | the OUs to choose from |
| `POST …/domain-join` | check |
| `POST …/domain-join/start` | prepare joining |
| `DELETE …/domain-join/{join}` | withdraw the waiting package |

### Verification

The agent's test uses an encrypted test directory to cover listing OUs, the right, a taken name, refusing a request outside the boundary, and that the connector only binds and searches. The Windows test asks a real machine for its edition, membership and a domain that does not exist. The database test takes the check from the panel's endpoint to the agent and the test directory.

The tests of joining use a made-up device and directory to cover the encryption, refusing a grant for another purpose or device, taking a package once, an interruption, expiry, withdrawal and a lost key. The database test also shows that no package stays on the server once a join has ended. The test of the confirmation covers an answer from before the restart, an account first not accepted and then accepted, a membership that did not come about, and the uncertain state. No test joins the machine it runs on to a real domain. The trial with a real domain is part of the [final verification](vegso-ellenorzes.md#english); there is no test domain at present.
