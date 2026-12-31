# Linux-asztal távsegítése / Remote support of a Linux desktop

[English](#english)

## Magyar

MIDAS-088, MIDAS-089 · X11- és Wayland-asztal. **Valódi asztali gépen, emberrel még nem próbáltuk ki**; a [végső ellenőrzés](vegso-ellenorzes.md) része.

### Hol használható?

| Rendszer | Wayland-asztal | X11-asztal | Videókódoló |
| --- | --- | --- | --- |
| Debian 12 és 13 | GNOME (alap) | van; a bejelentkezésnél „GNOME on Xorg”, Xfce vagy más X11-asztal | a rendszer tárolójából |
| Ubuntu 24.04 | GNOME (alap) | van; a bejelentkezésnél „Ubuntu on Xorg” | a rendszer tárolójából |
| Ubuntu 26.04 | GNOME (alap) | a GNOME-hoz nincs; például Xfce-vel | a rendszer tárolójából |
| Rocky Linux 9 | GNOME (alap) | van, elavultnak jelölve | **az alaptárolókban nincs szoftveres H.264**; alkalmas videókártya vagy külön tároló kell |
| Rocky Linux 10 | GNOME (alap) | nincs | ugyanaz, mint a 9-esnél |

Kódolót nem csomagolunk, ahogy Windowson sem. A program a GStreamer ismert H.264-kódolói közül az elsőt használja, amelyik valóban működik: NVIDIA, VA-API, x264, OpenH264. Ha egy sincs, a gép nem jelenik meg támogathatóként, és a program ezt kiírja.

### Telepítés

A gépre a szokásos agent mellé az asztali csomag is kell:

```sh
sudo apt install midas-agent-desktop      # Debian, Ubuntu
sudo dnf install midas-agent-desktop      # Rocky Linux
```

Ezután a gép rendszergazdája kapcsolja be az `/etc/midas-agent/config.json` fájlban a `"remote_support": true` beállítást, és indítsa újra az agentet. A felhasználónak újra be kell jelentkeznie.

### Hogyan működik?

- A `midas-agent-desktop` a felhasználó asztalával indul, a **felhasználó saját jogaival**. Rendszergazdai joga nincs, hálózatot nem használ.
- Az agent szolgáltatása tartja a böngésző kapcsolatát és az engedélyt. A két programot egy helyi csatorna köti össze; hogy melyik felhasználóé a túloldal, azt a kernel mondja meg.
- Kérésre ablak nyílik a technikus és a szervezet nevével. A kezdő fókusz az Elutasítás, az Engedélyezés egy másodpercig nem nyomható meg, és lejáratkor nem jön létre kapcsolat.
- A munkamenet alatt egy sáv mutatja, ki látja a gépet. A Befejezés, a sáv bezárása vagy a program leállása azonnal véget vet a kapcsolatnak.
- Zárolásnál, felhasználóváltásnál és kijelentkezésnél a munkamenet egy-két másodpercen belül véget ér. Új kérés kell.

### Wayland: két kérdés

Waylanden egyetlen program sem láthatja magától a képernyőt; a rendszer kérdezi meg a felhasználót. Ezért két ablak jön egymás után:

1. **A MIDAS ablaka:** ki szeretne kapcsolódni, és melyik szervezettől.
2. **A rendszer ablaka:** melyik képernyőt osztja meg. Be kell kapcsolni benne a távoli vezérlést is („Távoli interakció engedélyezése” vagy hasonló); enélkül a munkamenet nem indul el. Egy percig várunk a válaszra, addig a technikus „kép még nincs” feliratot lát.

- Az engedélyt nem jegyezzük meg: minden munkamenet újra kérdez.
- Ha a felhasználó a rendszer saját jelzésénél állítja le a megosztást, a munkamenet véget ér.
- **A MIDAS sávja Waylanden más ablakok alá kerülhet**, mert ezt egy program ott nem tudja megakadályozni. A megosztást ilyenkor is mutatja a rendszer saját jelzése a felső sávban, és ott is leállítható.
- Az elrendezésből hiányzó betűket a rendszer írja be; hogy minden asztal elfogadja-e, a kézi próba mutatja meg.

### Eltérés a Windowstól

- Rendszergazdai mód és UAC nincs; az ilyen kérést a gép elutasítja. Rendszergazdai munkához a [terminál](terminal.md) való.
- Vágólap és fájlátvitel egyelőre nincs a munkamenetben; fájlokhoz a [háttéreszközök](hattereszkozok.md) használhatók.
- Bejelentkezett felhasználó nélkül nem indítható.

### Védelmi beállítás

Az agent szolgáltatása alapból saját felhasználói névtérben fut (`PrivateUsers=yes`). Onnan minden más fiók egyformának látszik, ezért az asztali csomag ezt az egy beállítást kikapcsolja, és mappát ad a helyi csatornának. Szerverre ne telepítsd; ott az eredeti beállítás marad. Eltávolításkor minden visszaáll.

### Ellenőrzés

A CI minden feltöltésnél Ubuntu 24.04-en, valódi X-kiszolgálón próbálja a képet, az egeret, a billentyűzetet, a kiosztásból hiányzó betűt és a kódolókat. Egy böngészőutánzattal végigjátssza a kapcsolatot a képtől a visszaküldött egérmozgásig. Hamis kísérőprogrammal ellenőrzi a jóváhagyást, az elutasítást, a zárolt asztalt és az eltűnő ablakot. A Wayland-részt utánzott rendszerablakkal és valódi PipeWire-képpel próbálja: színhelyes kép, pontosan megérkező bevitel, elutasítás, a megosztás leállítása, és hogy nem kérünk tartós engedélyt. A csomagot hat rendszeren telepíti és eltávolítja.

## English

MIDAS-088, MIDAS-089 · X11 and Wayland desktops. **Not yet tried by a person on a real desktop**; part of the [final verification](vegso-ellenorzes.md#english).

### Where does it work?

| System | Wayland desktop | X11 desktop | Video encoder |
| --- | --- | --- | --- |
| Debian 12 and 13 | GNOME (default) | yes; “GNOME on Xorg” at sign-in, Xfce or another X11 desktop | from the system's repository |
| Ubuntu 24.04 | GNOME (default) | yes; “Ubuntu on Xorg” at sign-in | from the system's repository |
| Ubuntu 26.04 | GNOME (default) | not for GNOME; with Xfce, for example | from the system's repository |
| Rocky Linux 9 | GNOME (default) | yes, marked as deprecated | **no software H.264 in the base repositories**; needs a suitable graphics card or another repository |
| Rocky Linux 10 | GNOME (default) | none | as with 9 |

No encoder is shipped, as on Windows. The program uses the first of the H.264 encoders it knows in GStreamer that really works: NVIDIA, VA-API, x264, OpenH264. With none, the device is not offered for support, and the program says so.

### Installation

Besides the usual agent the device needs the desktop package:

```sh
sudo apt install midas-agent-desktop      # Debian, Ubuntu
sudo dnf install midas-agent-desktop      # Rocky Linux
```

Then the device's administrator sets `"remote_support": true` in `/etc/midas-agent/config.json` and restarts the agent. The user has to sign in again.

### How does it work?

- `midas-agent-desktop` starts with the user's desktop and has **only the user's own rights**. It has no administrator rights and uses no network.
- The agent's service holds the browser's connection and the permission. A local channel joins the two programs; the kernel says whose program is at the other end.
- A request opens a window with the names of the technician and the organisation. Decline has the focus at first, Allow cannot be pressed for a second, and no connection is made when the request expires.
- During the session a bar shows who can see the computer. End, closing the bar or the end of the program stops the connection at once.
- Locking the screen, switching users or signing out ends the session within a second or two. A new request is needed.

### Wayland: two questions

On Wayland no program can see the screen by itself; the system asks the user. So two windows follow each other:

1. **The MIDAS window:** who wants to connect, and from which organisation.
2. **The system's window:** which screen to share. Remote control has to be turned on in it too (“Allow remote interaction” or similar); without it the session does not start. We wait a minute for the answer, and the technician sees “no picture yet” meanwhile.

- The permission is not kept: every session asks again.
- When the user ends the sharing at the system's own sign, the session ends.
- **On Wayland the MIDAS bar can end up below other windows**, because a program cannot prevent that there. The system's own sign in the top bar still shows the sharing, and can stop it.
- Letters missing from the layout are entered by the system; the manual trial has to show whether every desktop accepts them.

### Different from Windows

- There is no administrative mode and no UAC; the device declines such a request. The [terminal](terminal.md#english) is there for administrative work.
- The session has no clipboard or file transfer yet; use the [background tools](hattereszkozok.md#english) for files.
- It cannot be started without a signed-in user.

### Protection setting

The agent's service normally runs in a user namespace of its own (`PrivateUsers=yes`). From there every other account looks the same, so the desktop package turns this one setting off and provides a folder for the local channel. Do not install it on servers; the original setting stays there. Removing the package restores everything.

### Verification

On every push CI tries the picture, the mouse, the keyboard, a letter missing from the layout and the encoders on Ubuntu 24.04 with a real X server. With a stand-in for the browser it plays the connection through, from the picture to the pointer movement sent back. With a stand-in for the companion it checks consent, refusal, a locked desktop and a window that disappears. The Wayland part is tried with a stand-in for the system's window and a real picture from PipeWire: right colours, input arriving exactly, refusal, the end of the sharing, and that no lasting permission is asked for. The package is installed and removed on six systems.
