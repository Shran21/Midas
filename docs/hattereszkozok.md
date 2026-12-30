# Fájlok, folyamatok és szolgáltatások / Files, processes and services

[Magyar](#magyar) | [English](#english)

## Magyar

2026. december 30. · MIDAS-070 · SEC-01, SERVER-01, UI-02

Az eszközoldal **Fájlkezelő**, valamint **Folyamatok és szolgáltatások** füle távsegítés nélkül, bejelentkezett felhasználó nélkül is működik. A két fül egy közös munkamenetet használ.

### Bekapcsolás a gépen

Alapból ki van kapcsolva. A gép rendszergazdája az agent beállításfájljában kapcsolja be (`"tools": true`), majd újraindítja a szolgáltatást. Linuxon a rendszergazdai műveletekhez ugyanaz a külön engedélyezett segéd kell, mint a [teljes jogú terminálhoz](terminal.md#bekapcsolás-a-gépen); nélküle csak a szolgáltatásfiók választható.

### Fiók és jogok

Megnyitáskor a kezelő kiválasztja, melyik fiók jogaival dolgozik: az agent fiókja, Windowson a bejelentkezett felhasználó, Linuxon a root. A műveletet az operációs rendszer ennek a fióknak a jogai szerint engedi vagy utasítja el.

A kezelőnek a MIDAS-ban is kell jog, eszközre szűkítve:

| Jog | Mit enged | Friss passkey |
| --- | --- | --- |
| `files.read` | mappák megnézése, letöltés | nem |
| `files.write` | feltöltés, új mappa, átnevezés, törlés | igen |
| `system.manage` | folyamatok és szolgáltatások listája és kezelése | igen |

A kiszolgáló a munkamenethez aláírt, egyszer használható engedélyt ad, amely a fiókot és a jogok pontos körét is megnevezi. A körön kívüli kérést a kiszolgáló és az agent egymástól függetlenül is elutasítja. Ha a kezelő egy jogát megvonják, a munkamenet legkésőbb 5 másodpercen belül lezárul, új művelet pedig azonnal sem indul.

### Fájlok

- Csak a gép saját kötetei érhetők el. Hálózati megosztás, eszköz és `..` nem adható meg.
- A mappalista legfeljebb 5000 elemet mutat, és jelzi, ha nem teljes.
- A feltöltött fájl ideiglenes néven érkezik, és csak hiánytalanul kapja meg a nevét. Meglévő fájlt csak megerősítés után ír felül; Linuxon a felülírt fájl jogai és tulajdonosa megmarad. Egy fájl legfeljebb 16 GiB.
- A törlés végleges, nem kerül a lomtárba. Mappa a teljes tartalmával csak külön megerősítés után törölhető. Hivatkozásnál maga a hivatkozás törlődik, a célja nem.
- A kötetek és a legfelső szintű mappáik (például `C:\Windows` vagy `/etc`) nem törölhetők és nem nevezhetők át.

### Folyamatok és szolgáltatások

- A folyamat leállítása azonnali, mentés nélkül. A kérés az indulási időt is tartalmazza, így egy újra kiosztott azonosító miatt nem áll le más program.
- Szolgáltatás indítható, leállítható és újraindítható. A gép legfeljebb 45 másodpercig várja Windowson a kért állapotot.
- A MIDAS saját szolgáltatása és folyamata nem állítható le innen.

### Mikor zárul be

A **Bezárás** gombbal, a két fül elhagyásakor, a jog vagy a bejelentkezés megszűnésekor, a kapcsolat megszakadásakor, 30 perc tétlenség után és legkésőbb 8 óra múlva. A félbemaradt feltöltés ideiglenes fájlja törlődik. Egy megkezdett mappatörlés a munkamenet lezárása után is befejeződhet.

### Napló

Külön bejegyzést kap a munkamenet megnyitása és vége, minden letöltés és feltöltés (útvonal, méret, SHA-256), új mappa, átnevezés, törlés, folyamat-leállítás és szolgáltatásművelet, a gép válaszával együtt. Ha a kapcsolat közben szakad meg, a bejegyzés „megszakadt”, mert a tényleges eredmény nem ismert. A megnézett mappáknak csak a száma kerül a naplóba. A panel a munkamenet műveleteit és eredményüket is mutatja.

### Ellenőrzés

Az agent tesztjei valódi fájlokkal dolgoznak egy ideiglenes mappában: oda-vissza másolás ujjlenyomattal, felülírás, átnevezés, törlés, hivatkozások, és a hatókörön kívüli kérések elutasítása. A Windows-teszt a szolgáltatáslistát és a személyazonosság átvételét vizsgálja; a tesztek szolgáltatást nem indítanak és nem állítanak le. Az adatbázisos teszt a böngésző csatornájától az agentig követi a műveleteket, a jogvesztéssel és a naplóval együtt. A telepített agenttel végzett próba a [végső ellenőrzés](vegso-ellenorzes.md) része.

## English

December 30, 2026 · MIDAS-070 · SEC-01, SERVER-01, UI-02

The **File manager** and **Processes and services** tabs of the device page work without remote support and with nobody signed in. The two tabs share one session.

### Turning it on for a device

It is off by default. The device's administrator turns it on in the agent's configuration file (`"tools": true`) and restarts the service. On Linux, administration needs the same separately enabled helper as the [terminal with full rights](terminal.md#turning-it-on-for-a-device); without it only the service account can be chosen.

### Account and rights

On opening, the operator chooses whose rights to work with: the agent's account, on Windows the signed-in user, on Linux root. The operating system allows or refuses each operation by the rights of that account.

The operator needs a right in MIDAS as well, scoped to the device:

| Right | What it allows | Fresh passkey |
| --- | --- | --- |
| `files.read` | looking at folders, downloading | no |
| `files.write` | uploading, new folder, renaming, deleting | yes |
| `system.manage` | listing and managing processes and services | yes |

The server signs a single-use grant for the session that names the account and the exact extent of the rights. The server and the agent each refuse a request outside it on their own. When one of the operator's rights is withdrawn, the session closes within 5 seconds, and nothing new starts even before that.

### Files

- Only the device's own volumes can be reached. A network share, a device or `..` cannot be given.
- A folder listing shows at most 5000 entries and says when it is not complete.
- An uploaded file arrives under a temporary name and gets its own only when it is whole. It overwrites an existing file only after confirmation; on Linux the overwritten file keeps its mode and owner. A file is at most 16 GiB.
- Deleting is final; nothing goes to the recycle bin. A folder with its whole content is deleted only after a separate confirmation. Of a link the link itself is deleted, not its target.
- Volumes and the folders at their top (such as `C:\Windows` or `/etc`) cannot be deleted or renamed.

### Processes and services

- A process ends at once, without saving. The request holds its start time too, so a reused number does not end another program.
- A service can be started, stopped and restarted. On Windows the device waits at most 45 seconds for the requested state.
- MIDAS's own service and process cannot be stopped from here.

### When it closes

With the **Close** button, on leaving both tabs, when the right or the sign-in is lost, when the connection breaks, after 30 minutes without activity, and after 8 hours at the latest. The temporary file of an unfinished upload is deleted. A folder deletion that has begun may finish after the session closes.

### Audit

The opening and the end of the session, every download and upload (path, size, SHA-256), new folder, renaming, deletion, ended process and service operation get an entry of their own, together with the device's answer. When the connection breaks meanwhile, the entry says interrupted, because the real result is unknown. Of the folders looked at only the number is recorded. The panel also shows the operations of the session with their results.

### Verification

The agent's tests work with real files in a temporary folder: copying there and back with a digest, overwriting, renaming, deleting, links, and refusing requests outside the scope. The Windows test covers the list of services and taking on an identity; the tests start and stop no service. The database test follows the operations from the browser's channel to the agent, including a lost right and the audit. The trial on an installed agent is part of the [final verification](vegso-ellenorzes.md#english).
