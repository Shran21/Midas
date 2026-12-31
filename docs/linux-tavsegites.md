# Linux-asztal távsegítése / Remote support of a Linux desktop

[English](#english)

## Magyar

MIDAS-088 · X11-asztal. A Wayland külön feladat (MIDAS-089). **Valódi asztali gépen, emberrel még nem próbáltuk ki**; a [végső ellenőrzés](vegso-ellenorzes.md) része.

### Hol használható?

| Rendszer | X11-asztal | Videókódoló |
| --- | --- | --- |
| Debian 12 és 13 | van; a bejelentkezésnél „GNOME on Xorg”, Xfce vagy más X11-asztal | a rendszer tárolójából |
| Ubuntu 24.04 | van; a bejelentkezésnél „Ubuntu on Xorg” | a rendszer tárolójából |
| Ubuntu 26.04 | a GNOME-hoz nincs; például Xfce-vel | a rendszer tárolójából |
| Rocky Linux 9 | van, elavultnak jelölve | **az alaptárolókban nincs szoftveres H.264**; alkalmas videókártya vagy külön tároló kell |
| Rocky Linux 10 | nincs | – |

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

### Eltérés a Windowstól

- Rendszergazdai mód és UAC nincs; az ilyen kérést a gép elutasítja. Rendszergazdai munkához a [terminál](terminal.md) való.
- Vágólap és fájlátvitel egyelőre nincs a munkamenetben; fájlokhoz a [háttéreszközök](hattereszkozok.md) használhatók.
- Bejelentkezett felhasználó nélkül nem indítható.

### Védelmi beállítás

Az agent szolgáltatása alapból saját felhasználói névtérben fut (`PrivateUsers=yes`). Onnan minden más fiók egyformának látszik, ezért az asztali csomag ezt az egy beállítást kikapcsolja, és mappát ad a helyi csatornának. Szerverre ne telepítsd; ott az eredeti beállítás marad. Eltávolításkor minden visszaáll.

### Ellenőrzés

A CI minden feltöltésnél Ubuntu 24.04-en, valódi X-kiszolgálón próbálja a képet, az egeret, a billentyűzetet, a kiosztásból hiányzó betűt és a kódolókat. Egy böngészőutánzattal végigjátssza a kapcsolatot a képtől a visszaküldött egérmozgásig. Hamis kísérőprogrammal ellenőrzi a jóváhagyást, az elutasítást, a zárolt asztalt és az eltűnő ablakot. A csomagot hat rendszeren telepíti és eltávolítja.

## English

MIDAS-088 · X11 desktops. Wayland is a task of its own (MIDAS-089). **Not yet tried by a person on a real desktop**; part of the [final verification](vegso-ellenorzes.md#english).

### Where does it work?

| System | X11 desktop | Video encoder |
| --- | --- | --- |
| Debian 12 and 13 | yes; “GNOME on Xorg” at sign-in, Xfce or another X11 desktop | from the system's repository |
| Ubuntu 24.04 | yes; “Ubuntu on Xorg” at sign-in | from the system's repository |
| Ubuntu 26.04 | not for GNOME; with Xfce, for example | from the system's repository |
| Rocky Linux 9 | yes, marked as deprecated | **no software H.264 in the base repositories**; needs a suitable graphics card or another repository |
| Rocky Linux 10 | none | – |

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

### Different from Windows

- There is no administrative mode and no UAC; the device declines such a request. The [terminal](terminal.md#english) is there for administrative work.
- The session has no clipboard or file transfer yet; use the [background tools](hattereszkozok.md#english) for files.
- It cannot be started without a signed-in user.

### Protection setting

The agent's service normally runs in a user namespace of its own (`PrivateUsers=yes`). From there every other account looks the same, so the desktop package turns this one setting off and provides a folder for the local channel. Do not install it on servers; the original setting stays there. Removing the package restores everything.

### Verification

On every push CI tries the picture, the mouse, the keyboard, a letter missing from the layout and the encoders on Ubuntu 24.04 with a real X server. With a stand-in for the browser it plays the connection through, from the picture to the pointer movement sent back. With a stand-in for the companion it checks consent, refusal, a locked desktop and a window that disappears. The package is installed and removed on six systems.
