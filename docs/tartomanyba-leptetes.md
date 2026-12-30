# Tartományba léptetés / Joining a domain

[Magyar](#magyar) | [English](#english)

## Magyar

2026. december 30. · MIDAS-071 · AD-01, AD-05

Egy Windows-gép beléptetése előtt az eszközoldal **Tartomány** füle ellenőrzi a célgépet és a címtárat. Az ellenőrzés semmit nem változtat meg, sem a gépen, sem a címtárban. Maga a beléptetés a MIDAS-072 és a MIDAS-073 része, még nem érhető el. Linuxos gép beléptetése külön, későbbi terv.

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

### API

| Végpont | Művelet |
| --- | --- |
| `GET …/devices/{eszköz}/domain-join` | tartomány, connector és a legutóbbi ellenőrzés |
| `POST …/domain-join/units` | a választható OU-k |
| `POST …/domain-join` | ellenőrzés |

### Az ellenőrzés tesztjei

Az agent tesztje titkosított próbacímtárral igazolja az OU-k felsorolását, a jogot, a foglalt nevet, a határon kívüli kérés elutasítását, és azt, hogy a connector csak bejelentkezik és keres. A Windows-teszt valódi gépen kérdezi le a kiadást, a tagságot és egy nem létező tartományt. Az adatbázisos teszt a panel végpontjától az agentig és a próbacímtárig viszi végig az ellenőrzést. Valódi tartománnyal végzett próba a [végső ellenőrzés](vegso-ellenorzes.md) része; tesztdomain jelenleg nincs.

## English

December 30, 2026 · MIDAS-071 · AD-01, AD-05

Before a Windows device joins a domain, the **Domain** tab of the device page checks the device and the directory. The check changes nothing, neither on the device nor in the directory. Joining itself is part of MIDAS-072 and MIDAS-073 and is not available yet. Joining a Linux device is a later, separate design.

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

### API

| Endpoint | Operation |
| --- | --- |
| `GET …/devices/{device}/domain-join` | the domain, the connector and the latest check |
| `POST …/domain-join/units` | the OUs to choose from |
| `POST …/domain-join` | check |

### Verification

The agent's test uses an encrypted test directory to cover listing OUs, the right, a taken name, refusing a request outside the boundary, and that the connector only binds and searches. The Windows test asks a real machine for its edition, membership and a domain that does not exist. The database test takes the check from the panel's endpoint to the agent and the test directory. The trial with a real domain is part of the [final verification](vegso-ellenorzes.md#english); there is no test domain at present.
