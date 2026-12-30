# Terminál / Terminal

[Magyar](#magyar) | [English](#english)

## Magyar

2026. december 30. · MIDAS-069 · SEC-01, SERVER-01, UI-02

Az eszközoldal **Terminál** fülén parancssor nyitható a gépen, bejelentkezett felhasználó és grafikus felület nélkül is, tehát Server Core és Linux-szerver esetén is.

### Bekapcsolás a gépen

A terminál alapból ki van kapcsolva. A gép rendszergazdája az agent beállításfájljában kapcsolja be (`"terminal": true`), majd újraindítja a szolgáltatást.

Linuxon a szolgáltatásfiók terminálja ugyanabban a zárt környezetben fut, mint az agent, ezért rendszergazdai munkára nem alkalmas. A teljes jogú terminálhoz egy külön segédet is engedélyezni kell:

```bash
sudo systemctl enable --now midas-terminal.socket
```

Ez tudatos döntést kíván: amíg a segéd engedélyezve van, az agent fiókja rajta keresztül root jogot kaphat. A segéd csak akkor indít parancssort, ha a root tulajdonú beállításfájlban a terminál be van kapcsolva. Ugyanez a segéd végzi a [fájl- és szolgáltatásműveleteket](hattereszkozok.md) rootként, ha a `tools` beállítás is engedi.

### Fiókok

| Fiók | Windows | Linux |
| --- | --- | --- |
| Az agent fiókja | `NT AUTHORITY\SYSTEM`, teljes jog a gépen | `midas-agent`, korlátozott környezetben |
| Bejelentkezett felhasználó | a felhasználó szokásos, nem emelt jogaival | nincs |
| Teljes rendszergazda | nincs külön | `root`, a külön engedélyezett segéddel |

Megnyitás előtt a kezelő választ a gépen elérhető parancssorok (PowerShell 7, Windows PowerShell 5.1, cmd, Bash) és fiókok közül. A panel a fiók valódi nevét mutatja. Ha közben más jelentkezik be, a terminál nem nyílik meg.

### Jogosultság és engedély

- A `terminal.execute` jog kell hozzá az adott eszközre, és minden megnyitáshoz friss passkey.
- A kiszolgáló minden terminálhoz külön aláírt, egyszer használható engedélyt ad. Ez megnevezi a kezelőt, az ügyfelet, a gépet, a kapcsolatot, a parancssort, a fiókot és a leghosszabb időt. Az agent mást nem fogad el; szkript- vagy távsegítési engedély sem jó hozzá.
- Nyitott terminálnál a kiszolgáló 5 másodpercenként újra ellenőrzi a bejelentkezést és a jogot.

### Mikor zárul be

Bezárja a kezelő, az oldal elhagyása, a **Leállítás** gomb (más kezelőtől is), a jog vagy a bejelentkezés megszűnése, a kapcsolat megszakadása, 30 perc gépelés nélkül, és legkésőbb 8 óra. Az agent mindegyik esetben a parancssort az onnan indított programokkal együtt állítja le. Linuxon, a szolgáltatásfiók termináljában egy magát teljesen leválasztó program (`setsid`) ezt túlélheti; a root segédnél a systemd ezt is leállítja.

Egy gépen egyszerre egy terminál lehet nyitva. A szkriptfuttatástól független, de egy személyazonosság-megerősítés új bejelentkezést hoz létre, ezért a nyitott terminált bezárja.

### Napló

Rögzített: a megnyitás vagy elutasítása, a parancssor, a fiók, a leállítás, a befejezés módja, a kilépési kód és az átvitt bájtok száma. A beírt és kiírt szöveget a rendszer nem tárolja, mert jelszót tartalmazhat. A kiadott parancsok ezért a naplóból nem olvashatók vissza; ehhez a szkriptkönyvtár való.

### API

| Végpont | Művelet |
| --- | --- |
| `GET …/devices/{eszköz}/terminal` | a terminál WebSocket-csatornája |
| `GET …/devices/{eszköz}/terminals` | nyitott és legutóbbi terminálok |
| `DELETE …/terminals/{terminál}` | leállítás |

### Ellenőrzés

Az agent motorjának tesztjei a módosított, lejárt, ismételt és más géphez tartozó engedélyt, a lassú böngészőt, a tétlenséget és a megszakadt kapcsolatot vizsgálják. A Windows- és Linux-tesztek valódi parancssort indítanak: gépelés, átméretezés, kilépési kód, az elindított programok leállítása. Az adatbázisos teszt a böngésző csatornájától az agentig követi a terminált, a jogvesztéssel és a naplóval együtt. A telepített agenttel végzett próba a [végső ellenőrzés](vegso-ellenorzes.md) része.

## English

December 30, 2026 · MIDAS-069 · SEC-01, SERVER-01, UI-02

The **Terminal** tab of the device page opens a command line on the device, also with nobody signed in and without a graphical desktop, so also on Server Core and Linux servers.

### Turning it on for a device

The terminal is off by default. The device's administrator turns it on in the agent's configuration file (`"terminal": true`) and restarts the service.

On Linux the service account's terminal runs in the same sandbox as the agent, so it is no use for administration. A terminal with full rights needs a separate helper to be enabled as well:

```bash
sudo systemctl enable --now midas-terminal.socket
```

This is a deliberate decision: while the helper is enabled, the agent's account can get root rights through it. The helper starts a shell only when the terminal is on in the configuration file owned by root. The same helper does the [file and service operations](hattereszkozok.md#english) as root, when the `tools` setting allows them.

### Accounts

| Account | Windows | Linux |
| --- | --- | --- |
| The agent's account | `NT AUTHORITY\SYSTEM`, every right on the device | `midas-agent`, in a restricted environment |
| Signed-in user | with the user's ordinary rights, not elevated | none |
| Full administrator | none of its own | `root`, through the separately enabled helper |

Before opening, the operator picks from the shells (PowerShell 7, Windows PowerShell 5.1, cmd, Bash) and accounts the device has. The panel shows the account's real name. When somebody else signs in meanwhile, the terminal does not open.

### Permission and grant

- It needs the `terminal.execute` right on the device, and a fresh passkey for every opening.
- The server signs a separate single-use grant for every terminal. It names the operator, the customer, the device, the connection, the shell, the account and the longest time. The agent accepts nothing else, a script or remote-support grant included.
- While a terminal is open the server checks the sign-in and the right again every 5 seconds.

### When it closes

The operator, leaving the page, the **Stop** button (also another operator's), losing the right or the sign-in, a broken connection, 30 minutes without typing, and 8 hours at the latest close it. In every case the agent ends the shell with the programs started from it. On Linux, in the service account's terminal, a program that detaches itself completely (`setsid`) may survive; with the root helper systemd ends that too.

One terminal can be open on a device at a time. It is independent of script runs, but confirming your identity creates a new sign-in, which closes the open terminal.

### Audit

Recorded: opening or its refusal, the shell, the account, stopping, how it ended, the exit code and the number of bytes passed. What is typed and printed is not stored, because it may hold a password. The commands given therefore cannot be read back from the audit; the script library is for that.

### API

| Endpoint | Operation |
| --- | --- |
| `GET …/devices/{device}/terminal` | the terminal's WebSocket channel |
| `GET …/devices/{device}/terminals` | open and latest terminals |
| `DELETE …/terminals/{terminal}` | stop |

### Verification

The tests of the agent's engine cover changed, expired and repeated grants and those for another device, a slow browser, idleness and a broken connection. The Windows and Linux tests start real shells: typing, resizing, the exit code, ending the programs started. The database test follows a terminal from the browser's channel to the agent, including a lost right and the audit. The trial on an installed agent is part of the [final verification](vegso-ellenorzes.md#english).
