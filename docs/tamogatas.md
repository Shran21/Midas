# Támogatási mátrix és ismétlőpróbák / Support matrix and regression checks

[English](#english)

## Magyar

2026. december 30. · MIDAS-085 · PERF-03, UI-08, REMOTE-07

Ez a lap mutatja, melyik rendszeren mi bizonyított. Három szintet használ:

- **Próbált:** a CI minden feltöltésnél lefuttatja valódi telepítéssel vagy valódi programmal.
- **Kézi próbára vár:** elkészült, de valódi gépen vagy emberrel még nem próbáltuk; a [végső ellenőrzés](vegso-ellenorzes.md) része.
- **Nincs:** nem készült el, vagy a rendszer nem alkalmas rá.

Ügyfélnek csak a **próbált** sor ígérhető; a többi a kézi próba sikere után.

### Szerver

| Rendszer | Telepítés, frissítés, mentés, visszaállítás | Kézi próbára vár |
| --- | --- | --- |
| Debian 12 és 13, Ubuntu 24.04 és 26.04, Rocky Linux 9 és 10 (x64) | Próbált, systemd-s konténerben | valódi gép, nyilvános név, Let’s Encrypt; Rocky Linuxon SELinux és tűzfal |
| Windows Server 2022 és 2025 (x64) | Próbált, eldobható virtuális gépen | tiszta gép ablakos telepítővel, valódi újraindítás, nyilvános név |
| PostgreSQL 18, eturnal 1.12 | Próbált, a telepítő hozza magával | – |

### Agent

| Rendszer | Telepítés, beiratkozás, önfrissítés | Monitorozás, leltár | Szkript, terminál, fájlok | Rendszerfrissítések | Távsegítés |
| --- | --- | --- | --- | --- | --- |
| Windows 11 | Kézi próbára vár | Próbált (fejlesztői gépen) | Próbált (fejlesztői gépen) | Kézi próbára vár | Kézi próbára vár |
| Windows Server 2022, 2025 | Próbált | Próbált (2022) | Próbált (2022) | Kézi próbára vár | Kézi próbára vár |
| Windows 10 1809-től, Windows Server 2019 | Indulás ellenőrzött, kézi próbára vár | Kézi próbára vár | Kézi próbára vár | Kézi próbára vár | Kézi próbára vár |
| Windows Server 2016 | Indulás ellenőrzött, kézi próbára vár | Kézi próbára vár | Terminál **nincs**, a többi kézi próbára vár | Kézi próbára vár | Kézi próbára vár |
| Windows Server grafikus felület nélkül | Kézi próbára vár | Kézi próbára vár | Kézi próbára vár | Kézi próbára vár | Nincs |
| Debian 12 és 13, Ubuntu 24.04 és 26.04, Rocky Linux 9 és 10 | Próbált | Próbált (Ubuntu 24.04) | Próbált (Ubuntu 24.04) | Próbált (Debian 13, Ubuntu 24.04, Rocky Linux 10) | [X11- és Wayland-asztalon](linux-tavsegites.md) kézi próbára vár |

Az „indulás ellenőrzött” azt jelenti, hogy az agent és a tálcaprogram csak olyan Windows-függvényt igényel a betöltéshez, amely a Windows Server 2016-ban is megvan. A CI ezt minden feltöltésnél összeveti az átnézett [listával](../agent/agent-windows/service/imports.txt).

A [telepítés nélküli gyorssegítség](gyorssegitseg.md) programja a fenti Windowsokon indul; a teljes utat Windows 11-en próbáltuk, a képet más gépen, valódi felhasználóval még nem.

A Windows Server 2016 támogatása a [Microsoft közlése](https://www.microsoft.com/en-us/windows-server/blog/?p=8436) szerint 2027. január 12-én véget ér, ezért pilotba nem ajánlott.

### Panel

| Környezet | Állapot |
| --- | --- |
| Chromium-alapú böngésző (Chrome, Edge), asztali és mobilméret, világos és sötét téma, magyar és angol | Próbált, mintaadatokkal |
| Firefox, Safari, valódi telefon | Kézi próbára vár |
| Képernyőolvasó (Narrátor, NVDA) | Kézi próbára vár |

### Jogosultsági határok

A `boundaries` próba az összes bejelentkezést kérő végpontot végigpróbálja hiányzó, idegen, hamisított és lejárt hozzáféréssel, valamint pontosan a szükséges joggal: [a teljes táblázat](jogosultsagok.md#adminisztráció). Új végpont nem kerülhet be anélkül, hogy a joga itt szerepelne.

### Távsegítés határai (REMOTE-07)

Minden feltöltésnél lefut Windowson és Linuxon:

- a helyi Befejezés azonnal leállítja a képet és a bevitelt;
- a szerver visszavonása és a kapcsolat elvesztése megszünteti a felhatalmazást, megújítás nélkül legfeljebb 30 másodperc alatt;
- megváltozott felhasználó, munkamenet vagy asztal új engedélyt kér;
- a relé csak a két fél között továbbít, tiltott cél felé nem;
- a kép minősége követi a [hálózat változását](meresek/halozati-profilok.md).

### Háttérmunka távsegítés alatt (PERF-03)

Az ismétlőpróba hiányt talált: a szerver már megvárta a távsegítés végét, mielőtt frissítést, ütemezett szkriptet, újraindítást vagy agentfrissítést indított, az agent saját ütemezett gyűjtései viszont nem. Javítva: a leltár, az állapotellenőrzés és a frissítéskeresés is [megvárja](leltar.md#ütemezés-és-változások).

### Az ismétlőpróba találatai

| Találat | Javítás |
| --- | --- |
| Az agent Windows Server 2016-on el sem indult volna, mert egy csak 1809-től létező függvényt igényelt. | A függvényt futás közben keresi; ahol nincs, csak a terminál marad ki. |
| Az agent ütemezett gyűjtései távsegítés alatt is futottak. | Megvárják a végét, legfeljebb egy óráig. |
| A végpontok jogainak leírása a 2. fázis óta hiányos volt. | A táblázat a próbából készül. |
| A panelen néhány halvány felirat nehezen volt olvasható, és szerkesztő nyitásakor, illetve egy művelet után elveszett a billentyűzetfókusz. | Erősebb színek; a fókusz az első mezőbe, majd vissza a gombra vagy a kártya címére kerül. |
| Linuxon a hibás agentfrissítés nem tért vissza régóta futó gépen (MIDAS-078). | Az időzítő a saját indulásától számol. |

## English

December 30, 2026 · MIDAS-085 · PERF-03, UI-08, REMOTE-07

This page shows what is proven on which system. It uses three levels:

- **Tried:** CI runs it on every push, with a real installation or the real program.
- **Awaits a manual trial:** finished, but not yet tried on a real machine or with people; part of the [final verification](vegso-ellenorzes.md#english).
- **None:** not built, or the system is not capable of it.

Promise a customer only what is **tried**; the rest after its manual trial succeeds.

### Server

| System | Installation, upgrade, backup, restoration | Awaits a manual trial |
| --- | --- | --- |
| Debian 12 and 13, Ubuntu 24.04 and 26.04, Rocky Linux 9 and 10 (x64) | Tried, in a container with systemd | real machine, public name, Let’s Encrypt; SELinux and the firewall on Rocky Linux |
| Windows Server 2022 and 2025 (x64) | Tried, on a throwaway virtual machine | clean machine with the installer's window, a real restart, public name |
| PostgreSQL 18, eturnal 1.12 | Tried, the installer brings them | – |

### Agent

| System | Installation, enrolment, self-update | Monitoring, inventory | Scripts, terminal, files | System updates | Remote support |
| --- | --- | --- | --- | --- | --- |
| Windows 11 | Awaits a manual trial | Tried (on the development machine) | Tried (on the development machine) | Awaits a manual trial | Awaits a manual trial |
| Windows Server 2022, 2025 | Tried | Tried (2022) | Tried (2022) | Awaits a manual trial | Awaits a manual trial |
| Windows 10 from 1809, Windows Server 2019 | Start checked, awaits a manual trial | Awaits a manual trial | Awaits a manual trial | Awaits a manual trial | Awaits a manual trial |
| Windows Server 2016 | Start checked, awaits a manual trial | Awaits a manual trial | **No** terminal, the rest awaits a manual trial | Awaits a manual trial | Awaits a manual trial |
| Windows Server without a graphical interface | Awaits a manual trial | Awaits a manual trial | Awaits a manual trial | Awaits a manual trial | None |
| Debian 12 and 13, Ubuntu 24.04 and 26.04, Rocky Linux 9 and 10 | Tried | Tried (Ubuntu 24.04) | Tried (Ubuntu 24.04) | Tried (Debian 13, Ubuntu 24.04, Rocky Linux 10) | [X11 and Wayland desktops](linux-tavsegites.md#english) await a manual trial |

“Start checked” means that the agent and the tray program need only Windows functions for loading that Windows Server 2016 has too. CI compares this with the reviewed [list](../agent/agent-windows/service/imports.txt) on every push.

The program for [quick support without installation](gyorssegitseg.md#english) starts on the Windows versions above; the whole way was tried on Windows 11, the picture not yet on another computer with a real user.

According to [Microsoft](https://www.microsoft.com/en-us/windows-server/blog/?p=8436), support for Windows Server 2016 ends on January 12, 2027, so it is not recommended for the pilot.

### Panel

| Environment | State |
| --- | --- |
| Chromium-based browser (Chrome, Edge), desktop and mobile size, light and dark theme, Hungarian and English | Tried, with sample data |
| Firefox, Safari, a real phone | Awaits a manual trial |
| Screen reader (Narrator, NVDA) | Awaits a manual trial |

### Permission boundaries

The `boundaries` trial goes through every endpoint that asks for a sign-in, with missing, foreign, forged and expired access and with exactly the needed permission: [the whole table](jogosultsagok.md#administration). A new endpoint cannot get in without its permission being stated there.

### Boundaries of remote support (REMOTE-07)

Runs on Windows and Linux on every push:

- the local End button stops picture and input at once;
- a revocation by the server and a lost connection end the grant, without renewal within 30 seconds at most;
- a changed user, session or desktop needs a new permission;
- the relay forwards only between the two sides, not to a forbidden destination;
- picture quality follows a [changing network](meresek/halozati-profilok.md#english).

### Background work during remote support (PERF-03)

The regression check found a gap: the server already waited for the end of remote support before it started updates, scheduled scripts, restarts or agent updates, but the agent's own scheduled collecting did not. Fixed: the inventory, the health check and the update search [wait](leltar.md#schedule-and-changes) as well.

### Findings of the regression check

| Finding | Fix |
| --- | --- |
| The agent would not even have started on Windows Server 2016, because it needed a function that exists only from 1809 on. | It looks for the function at run time; where there is none, only the terminal is missing. |
| The agent's scheduled collecting ran during remote support too. | It waits for the end, for an hour at most. |
| The description of endpoint permissions had been incomplete since phase 2. | The table is made from the trial. |
| Some pale labels of the panel were hard to read, and the keyboard focus was lost when an editor opened or an operation finished. | Stronger colours; the focus goes to the first field, then back to the button or to the heading of its card. |
| On Linux a failed agent update did not return on a machine that had been up for long (MIDAS-078). | The timer counts from its own start. |
