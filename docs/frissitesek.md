# Frissítések / Updates

[English](#english)

## Magyar

2026. december 30. · MIDAS-064, MIDAS-065, MIDAS-066 · SERVER-01, SERVER-04

Az agent jelenti, milyen Windows-, alkalmazás- és Linux-csomagfrissítések hiányoznak a gépről. A kezelő jóváhagyja őket, a gép pedig a karbantartási ablakában telepíti. A telepítés akkor számít késznek, ha egy későbbi keresés már nem találja hiányzónak a frissítést.

### Bekapcsolás

A frissítéskezelés alapból ki van kapcsolva. A gép rendszergazdája az agent `config.json` fájljában az `updates` értékét (Windows, illetve Linux-csomagok), illetve az `applications` értékét (alkalmazások) `true`-ra állítja, majd újraindítja a szolgáltatást.

Az agent a Windows Update saját felületét és a gépen beállított forrást használja, WSUS esetén azt. A Windows automatikus frissítését nem kapcsolja ki: ha az be van állítva, a jóváhagyástól függetlenül is telepíthet. Illesztőprogramokat az agent nem kezel.

### Alkalmazások

Az alkalmazásokat az agent a WinGet `winget` forrásából frissíti, a Microsoft `Microsoft.WinGet.Client` moduljával. A környezetet az dönti el, kié a telepítés:

| Alkalmazás | Környezet | Feltétel a gépen |
| --- | --- | --- |
| Gépszintű | a szolgáltatás fiókja | PowerShell 7 és a minden felhasználónak telepített modul |
| A felhasználóé | a bejelentkezett felhasználó munkamenete, az ő szokásos jogaival | a modul a felhasználó számára is elérhető, valaki be van jelentkezve |

- A [WinGet parancssora rendszerfiókból nem támogatott](https://learn.microsoft.com/en-us/windows/package-manager/winget/troubleshooting), ezért nem azt használjuk. A modul rendszerfiókból csak PowerShell 7-ben fut.
- Az eszközoldal és az összesítő kiírja, ha a WinGet nem érhető el, és az okát: nincs PowerShell 7, modul vagy WinGet, a Windows-kiadás nem támogatott, vagy csoportházirend tiltja. A hiányzó részt az agent nem telepíti. Ezeken a gépeken az alkalmazás így nem frissíthető; ott a [saját MSI- és EXE-csomag](csomagok.md) használható.
- Ha a gépszintű lista nem olvasható, a felhasználó alkalmazásai sem jelennek meg, mert nem különböztethetők meg biztosan a gépszintűektől.
- A jóváhagyás a csomagot, a célverziót és a környezetet együtt rögzíti. Újabb verzió új jóváhagyást kér.
- A csomag feltételeit az agent nem fogadja el. A WinGet forrásának feltételeit a modul felügyelet nélküli futásnál magától elfogadja; az `applications` bekapcsolása ehhez való hozzájárulás.
- Bejelentkezett felhasználó nélkül a felhasználói alkalmazás frissítése egy óra múlva újra próbálkozik. Több bejelentkezett felhasználó közül az első aktív munkamenet számít.
- Ismeretlen telepített verziójú alkalmazás nem jelenik meg, mert a frissítése nem ellenőrizhető.

### Linux

Debian- és Ubuntu-gépen az apt, Rocky Linuxon a dnf végzi a frissítést, a gépen beállított tárhelyekből.

- **Külön segéd:** az agent fiókja továbbra sem telepíthet semmit. A telepítést egy rövid életű, root jogú segéd végzi (`midas-updates.socket`), amelyet csak az agent érhet el. Két műveletet ismer: keresés, és pontosan megnevezett csomagverziók telepítése. Csomagot nem töröl, tárhelyet nem módosít, tetszőleges parancsot nem futtat.
- **Bekapcsolás:** a segéd maga is ellenőrzi az `updates` beállítást, és csak akkor fogadja el, ha a `config.json` és a mappája a root tulajdona, és más nem írhatja. Ha valaki megszerezné az agent fiókját, a legtöbb, amit elérhetne, hogy a gép saját tárhelyeinek frissítései hamarabb települnek.
- **Csak a jóváhagyott:** telepítés előtt a segéd szimulációt futtat. Ha a frissítéshez másik, nem jóváhagyott csomag is kellene, vagy valamit törölni kellene, semmi nem települ, és ez látszik az eredményben. A hiányzó csomag jóváhagyása után a rendszer újra próbálja.
- A listában a frissítéshez szükséges új csomagok is szerepelnek. A panelen az összes nyitott Linux-csomag egyszerre is jóváhagyható.
- Módosított beállításfájlnál a gépen lévő változat marad meg.
- **Újraindítás:** Debianon és Ubuntun a rendszer jelzése (`/run/reboot-required`), Rocky Linuxon a `dnf needs-restarting` vagy az új kernel alapján jelenik meg az igény. Az agent Linux-gépet nem indít újra: a telepítés „újraindításra vár”, amíg a kezelő el nem végzi.
- Egy keresés legfeljebb 500 frissítést jelent.

### Keresés

Az agent induláskor, naponta egyszer, telepítés után és a panel „Keresés most” gombjára keres. A napi keresés megvárja a folyamatban lévő távsegítés végét. Sikertelen keresésnél a hibakód látszik, és a lista a korábbi állapotot mutatja.

### Jóváhagyás

- Az **Automatizálás** nézetben, `updates.manage` joggal az egész ügyfélre és friss passkeyjel.
- Egy csoportra vagy a teljes ügyfélre szól. Ajánlott először egy próbacsoportnak jóváhagyni, és az eredmény után mindenkinek.
- Egy frissítés egy pontos verziójára vonatkozik. Új verzióhoz új jóváhagyás kell.
- A telepítés előtt a szerver újra ellenőrzi, hogy a jóváhagyónak megvan-e még a joga az adott gépre.
- Visszavonható. A már megkezdett telepítést ez nem szakítja meg.
- Nem hagyható jóvá, amihez licencfeltételt kell elfogadni, vagy ami telepítés közben kérdezhet: ezeket valakinek a gépen kell telepítenie.

### Telepítés

- A [karbantartási ablakban](karbantartas.md) indul, ha abból még legalább egy óra hátravan. A telepítés túlnyúlhat az ablak végén, mert félbeszakítani nem biztonságos. Szerveren ablak nélkül nem indul; munkaállomáson ablak nélkül bármikor indulhat.
- Aktív távsegítés vagy futó szkript alatt nem indul. A várakozás oka az eszközoldalon látszik.
- Az agent csak az aláírt engedélyben szereplő frissítéseket telepíti, és egy engedélyt csak egyszer hajt végre. Megszakadt kapcsolat a telepítést nem állítja le; az eredményt a szerver utólag lekérdezi.
- Sikertelen frissítést a rendszer egy nap múlva próbál újra.

### Újraindítás

Ha a telepítés befejezéséhez újraindítás kell:

- **Munkaállomás:** ha a jóváhagyás engedte, a rendszer [újraindítást](karbantartas.md#újraindítás) kér 15 perces figyelmeztetéssel, legfeljebb három halasztással, a karbantartási ablakban. Ehhez a gépen a `restarts` beállítás is kell.
- **Szerver:** magától soha nem indul újra. Az eszközoldalon külön kell kérni.

A telepítés addig „újraindításra vár” állapotú. Az újraindulás után új keresés igazolja.

### API

| Végpont | Művelet |
| --- | --- |
| `GET /api/tenants/{id}/patches` | hiányzó frissítések és jóváhagyások |
| `PUT`, `DELETE …/patches/{frissítés}/{verzió}/{szint}/{hatókör}` | jóváhagyás, visszavonás; a szint `tenant` vagy `group` |
| `GET …/devices/{gép}/patches` | a gép hiányzó frissítései és telepítései |

Auditesemények: `patches.approve`, `patches.withdraw`, `patches.install`, `patches.end`.

### Ellenőrzés

Az adatbázisos teszt valódi agentkapcsolaton, helyettesített Windows Update-tel vizsgálja a próbacsoportra szűkített jóváhagyást, a telepítést, az újraindítást, az utólagos igazolást, a hamisan sikeresnek jelentett telepítést, a jogvesztést és a megszakadt kapcsolatot. Valódi Windows-frissítést egyik teszt sem keres és nem telepít. A Linux-segédet a CI régebbi Debian-, Ubuntu- és Rocky Linux-konténerben valódi tárhelyekkel futtatja, és ott valóban telepít. A WinGet-szkripteket a tesztek valódi PowerShellben, helyettesített modullal futtatják. A tesztgépes próba a [végső ellenőrzés](vegso-ellenorzes.md) része.

## English

December 30, 2026 · MIDAS-064, MIDAS-065, MIDAS-066 · SERVER-01, SERVER-04

The agent reports which Windows, application and Linux package updates a device is missing. An operator approves them, and the device installs them in its maintenance window. An installation counts as done when a later search no longer finds the update missing.

### Turning it on

Update management is off by default. An administrator of the device sets `updates` (Windows or Linux packages) or `applications` (applications) to `true` in the agent's `config.json` and restarts the service.

The agent uses Windows Update's own interface and the source configured on the device, WSUS included. It does not turn off Windows' automatic updates: where those are configured, they may install regardless of approvals. The agent does not handle drivers.

### Applications

The agent updates applications from WinGet's `winget` source, through Microsoft's `Microsoft.WinGet.Client` module. The context follows whose installation it is:

| Application | Context | Needed on the device |
| --- | --- | --- |
| Machine-wide | the service's account | PowerShell 7 and the module installed for all users |
| The user's | the signed-in user's session, with their ordinary rights | the module available to the user as well, and somebody signed in |

- [The WinGet command line is not supported in system context](https://learn.microsoft.com/en-us/windows/package-manager/winget/troubleshooting), so it is not used. With the system account the module runs only in PowerShell 7.
- The device page and the overview say when WinGet is not available, and why: no PowerShell 7, module or WinGet, an unsupported edition of Windows, or a group policy. The agent does not install the missing part. Applications on these devices cannot be updated this way; use [your own MSI and EXE packages](csomagok.md#english) there.
- When the machine-wide list cannot be read, the user's applications are not shown either, because the two cannot be told apart reliably.
- An approval fixes the package, the target version and the context together. A newer version needs a new approval.
- The agent does not accept a package's terms. In an unattended run the module accepts the terms of WinGet's source by itself; turning on `applications` is the consent to that.
- Without a signed-in user, the update of a user's application is tried again in an hour. With several users signed in, the first active session counts.
- An application whose installed version is unknown is not shown, because its update could not be checked.

### Linux

On Debian and Ubuntu devices apt does the updating, on Rocky Linux dnf, from the repositories configured on the device.

- **Separate helper:** the agent's account still may not install anything. A short-lived helper with root rights (`midas-updates.socket`), which only the agent can reach, does it. It knows two operations: a search, and installing exactly named package versions. It removes no package, changes no repository and runs no arbitrary command.
- **Turning it on:** the helper checks the `updates` setting itself, and trusts it only when `config.json` and its directory belong to root and nobody else can write them. Whoever took over the agent's account could at most have updates from the device's own repositories installed earlier.
- **Only what is approved:** the helper runs a simulation before it installs. When an update needs another package that is not approved, or something would have to be removed, nothing is installed and the result says so. After the missing package is approved, it is tried again.
- The list also contains new packages an update needs. All open Linux packages can be approved at once on the panel.
- For a modified configuration file, the version on the device is kept.
- **Restart:** the need shows from the system's own sign on Debian and Ubuntu (`/run/reboot-required`), and from `dnf needs-restarting` or a newer kernel on Rocky Linux. The agent does not restart a Linux device: the installation is "waiting for a restart" until the operator does it.
- One search reports at most 500 updates.

### Searching

The agent searches at start, once a day, after an installation, and on the panel's "Search now" button. The daily search waits for the end of a remote support session. When a search fails, its error code is shown and the list keeps the earlier state.

### Approval

- In the **Automation** view, with `updates.manage` for the whole customer and a fresh passkey.
- It is for a group or the whole customer. Approve for a trial group first, and for everyone after its result.
- It covers one exact revision of an update. A new revision needs a new approval.
- Before an installation the server checks again that whoever approved it still has the right for that device.
- It can be withdrawn. That does not interrupt an installation that already started.
- What needs consent to licence terms, or may ask questions while installing, cannot be approved: somebody has to install it at the device.

### Installation

- It starts in the [maintenance window](karbantartas.md#english) when at least an hour of it is left. It may run past the end of the window, because interrupting it is not safe. On a server without a window it does not start; on a workstation without one it may start at any time.
- It does not start during active remote support or while a script runs. The device page shows what it waits for.
- The agent installs only the updates named in the signed grant, and carries out a grant only once. A broken connection does not stop the installation; the server asks for the result later.
- A failed update is tried again after a day.

### Restart

When finishing the installation needs a restart:

- **Workstation:** when the approval allowed it, the system requests a [restart](karbantartas.md#restart) with a 15-minute warning and at most three postponements, within the maintenance window. The device also needs its `restarts` setting on.
- **Server:** it never restarts by itself. Request that separately on the device page.

Until then the installation is "waiting for a restart". A new search confirms it afterwards.

### API

| Endpoint | Operation |
| --- | --- |
| `GET /api/tenants/{id}/patches` | missing updates and approvals |
| `PUT`, `DELETE …/patches/{update}/{revision}/{level}/{scope}` | approve, withdraw; the level is `tenant` or `group` |
| `GET …/devices/{device}/patches` | the device's missing updates and installations |

Audit events: `patches.approve`, `patches.withdraw`, `patches.install`, `patches.end`.

### Verification

The database test uses a real agent connection with a stand-in for Windows Update. It covers an approval limited to a trial group, the installation, the restart, the later confirmation, an installation falsely reported as successful, a lost right and a broken connection. No test searches for or installs a real Windows update. CI runs the Linux helper in older Debian, Ubuntu and Rocky Linux containers against real repositories, and really installs there. The WinGet scripts run in real PowerShell with a stand-in for the module. The trial on test computers is part of the [final verification](vegso-ellenorzes.md#english).
