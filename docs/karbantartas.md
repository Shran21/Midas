# Karbantartási ablakok és újraindítás / Maintenance windows and restarts

[English](#english)

## Magyar

2026. december 29. · MIDAS-063 · SERVER-04, UI-05

A karbantartási ablak megadja, mikor indulhat ütemezett munka egy gépen. Az [ütemezett szkriptek](szkriptek.md#ütemezés) tartják be, és a megerősített újraindítás is.

### Megadás

- Az ablak a hét kiválasztott napjain, helyi időben megadott kezdéssel nyílik, 30 perc és 24 óra közötti ideig, a megadott időzónában. Átnyúlhat a következő napra. Az egymáshoz érő ablakok egynek számítanak.
- Megadható az ügyfélre, egy telephelyre vagy egy csoportra, az **Automatizálás** nézetben. Ehhez `policy.manage` jog és friss passkey kell. A változás auditált: `maintenance.window_set`, `maintenance.window_clear`.
- A gép a legmagasabb prioritású csoportja ablakát követi, ennek híján a telephelyéét, végül az ügyfélét. A sorrend megegyezik a [szabályzatokéval](szabalyzatok.md), de az ablak mindig egészben érvényes: a napok, a kezdés és a hossz nem keverednek a szintek között.

### Hatás

- Ütemezett szkript csak nyitott ablakban indul, és csak akkor, ha az időkorlátja is lejár az ablak vége előtt. Ezért a futó szkriptet nem kell félbeszakítani.
- **Szerveren** ablak nélkül nem indul ütemezett munka. **Munkaállomáson** ablak nélkül bármikor indulhat.
- A várakozó futásnál látszik az ok: a gép nem érhető el, foglalt, távsegítés zajlik, zárva az ablak, az időkorlát hosszabb az ablaknál, vagy a szervernek nincs ablaka. Lejárt futásnál az utolsó ok marad látható.
- A kezelő által azonnal indított szkriptre az ablak nem vonatkozik: ilyenkor a kezelő dönt az időpontról.
- Az eszközoldal „Szkriptek és feladatok” füle mutatja a gépre érvényes ablakot, a forrását és a következő nyitást.

### Újraindítás

Az eszközoldal „Újraindítás” fülén kérhető, `updates.manage` joggal, friss passkeyjel és a gép nevének beírásával. A szerver a jogot az engedély aláírásakor újra ellenőrzi.

- **Bekapcsolás:** alapból ki van kapcsolva. A gép rendszergazdája az agent `config.json` fájljában a `restarts` értékét `true`-ra állítja, majd újraindítja a szolgáltatást.
- **Időpont:** a kérés megvárja a gépet és a karbantartási ablakát, legfeljebb a megadott ideig. A figyelmeztetésnek bele kell férnie az ablakba. A kezelő külön jelölheti, hogy ablakon kívül is újraindulhat.
- **Figyelmeztetés:** a bejelentkezett, aktív felhasználók 1 és 60 perc közötti figyelmeztetést kapnak. Ha a kérés engedi, legfeljebb ötször elhalaszthatják, alkalmanként egy órával. Aktív felhasználó nélkül a gép azonnal újraindul. A lekapcsolódott munkamenetek nem kapnak üzenetet, és a nem mentett munka elvész.
- **Visszavonás:** a várakozás és a figyelmeztetés alatt lehetséges. Ha a figyelmeztetés alatt megszakad a kapcsolat, a gép nem indul újra.
- **Egyszeri végrehajtás:** az agent a kérést az újraindítás előtt tartósan feljegyzi, és ugyanazt többé nem hajtja végre. Az átadott kérést a szerver sem küldi újra.
- **Visszatérés:** az agent kapcsolódáskor jelenti, mióta fut az operációs rendszer. Az újraindítás csak akkor sikeres, ha a rendszer a kérés átadása után indult el; az újrakapcsolódás önmagában nem elég. Ha ez a figyelmeztetés végétől számított 15 percen belül nem történik meg, a kérés sikertelen: „nem tért vissza” vagy „nem indult újra”. A később visszatérő gép állapota javul.
- **Riasztás:** a várt leállás alatt nem nyílik offline riasztás. A határidő után igen.

Linuxon az agent korlátozott fiókkal fut, ezért nem tudja újraindítani a gépet; a panel ezt kiírja.

Auditesemények: `restart.request`, `restart.granted`, `restart.postpone`, `restart.end`.

### API

| Végpont | Művelet |
| --- | --- |
| `GET /api/tenants/{id}/maintenance-windows` | az ügyfél, a telephelyek és a csoportok a saját ablakukkal |
| `PUT`, `DELETE …/maintenance-windows/{szint}/{hatókör}` | ablak megadása, törlése |
| `GET …/devices/{gép}/maintenance` | a gépre érvényes ablak és állapota (`device.read`) |
| `GET`, `POST …/devices/{gép}/restarts` | újraindítások, új kérés |
| `DELETE …/restarts/{kérés}` | visszavonás |

A napok bitenként adhatók meg, a hétfő az 1-es érték. A kezdés az éjféltől számított perc.

## English

December 29, 2026 · MIDAS-063 · SERVER-04, UI-05

A maintenance window says when scheduled work may start on a device. [Scheduled scripts](szkriptek.md#scheduling) and confirmed restarts obey it.

### Setting a window

- A window opens on the chosen days of the week at a local start time, for between 30 minutes and 24 hours, in the given time zone. It may run into the next day. Windows that touch count as one.
- It can be set for the customer, a site or a group in the **Automation** view. This needs `policy.manage` and a fresh passkey. Changes are audited: `maintenance.window_set`, `maintenance.window_clear`.
- A device follows the window of its highest-priority group, failing that its site's, and finally the customer's. The order is that of the [policies](szabalyzatok.md#english), but a window always applies as a whole: its days, start and length are never mixed between levels.

### Effect

- A scheduled script starts only in an open window, and only when its time limit also ends before the window closes. A running script therefore never has to be cut off.
- **On a server** without a window no scheduled work starts. **On a workstation** without one it may start at any time.
- A waiting run shows its reason: the device is not reachable, it is busy, remote support is in progress, the window is closed, the time limit is longer than the window, or the server has no window. An expired run keeps the last reason.
- A script that an operator starts at once is not bound by the window: the operator decides on the time.
- The "Scripts and jobs" tab of the device page shows the window the device follows, its source and its next opening.

### Restart

It is requested on the "Restart" tab of the device page, with `updates.manage`, a fresh passkey and the device's name typed in. The server checks the right again when it signs the grant.

- **Turning it on:** off by default. An administrator of the device sets `restarts` to `true` in the agent's `config.json` and restarts the service.
- **Time:** the request waits for the device and its maintenance window, at most for the given time. The warning has to fit into the window. The operator can explicitly allow a restart outside the window.
- **Warning:** signed-in, active users get a warning of between 1 and 60 minutes. When the request allows it, they can postpone it at most five times, by an hour each. Without an active user the device restarts at once. Disconnected sessions get no message, and unsaved work is lost.
- **Withdrawal:** possible while it waits and during the warning. When the connection breaks during the warning, the device does not restart.
- **Carried out once:** the agent writes the request down durably before the restart and never carries out the same one again. The server does not send a request again once it was handed over.
- **Return:** on connecting, the agent reports how long the operating system has been running. A restart succeeds only when the system started after the request was handed over; reconnecting alone is not enough. When that does not happen within 15 minutes after the end of the warning, the request fails: "did not return" or "did not restart". The state is corrected when the device returns later.
- **Alerts:** no offline alert opens during the expected downtime. After the deadline it does.

On Linux the agent runs under a restricted account, so it cannot restart the device; the panel says so.

Audit events: `restart.request`, `restart.granted`, `restart.postpone`, `restart.end`.

### API

| Endpoint | Operation |
| --- | --- |
| `GET /api/tenants/{id}/maintenance-windows` | the customer, its sites and groups with their own windows |
| `PUT`, `DELETE …/maintenance-windows/{level}/{scope}` | set or remove a window |
| `GET …/devices/{device}/maintenance` | the window the device follows and its state (`device.read`) |
| `GET`, `POST …/devices/{device}/restarts` | restarts, new request |
| `DELETE …/restarts/{request}` | withdraw |

Days are bits, with Monday as 1. The start is in minutes from midnight.
