# Karbantartási ablakok / Maintenance windows

[English](#english)

## Magyar

2026. december 29. · MIDAS-063 · SERVER-04, UI-05

A karbantartási ablak megadja, mikor indulhat ütemezett munka egy gépen. Jelenleg az [ütemezett szkriptek](szkriptek.md#ütemezés) tartják be. A megerősített újraindítás a MIDAS-063 folyamatban lévő része.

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

### API

| Végpont | Művelet |
| --- | --- |
| `GET /api/tenants/{id}/maintenance-windows` | az ügyfél, a telephelyek és a csoportok a saját ablakukkal |
| `PUT`, `DELETE …/maintenance-windows/{szint}/{hatókör}` | ablak megadása, törlése |
| `GET …/devices/{gép}/maintenance` | a gépre érvényes ablak és állapota (`device.read`) |

A napok bitenként adhatók meg, a hétfő az 1-es érték. A kezdés az éjféltől számított perc.

## English

December 29, 2026 · MIDAS-063 · SERVER-04, UI-05

A maintenance window says when scheduled work may start on a device. At present [scheduled scripts](szkriptek.md#scheduling) obey it. Confirmed restarts are the part of MIDAS-063 still in progress.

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

### API

| Endpoint | Operation |
| --- | --- |
| `GET /api/tenants/{id}/maintenance-windows` | the customer, its sites and groups with their own windows |
| `PUT`, `DELETE …/maintenance-windows/{level}/{scope}` | set or remove a window |
| `GET …/devices/{device}/maintenance` | the window the device follows and its state (`device.read`) |

Days are bits, with Monday as 1. The start is in minutes from midnight.
