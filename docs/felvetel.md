# Felvétel a távsegítésről / Recording remote support

[English](#english)

## Magyar

MIDAS-092 · Egy ügyfél kérheti, hogy a távsegítésekről képfelvétel készülhessen. **Alapból ki van kapcsolva.** Telepített agenttel, valódi munkamenetben még nem próbáltuk ki; a [végső ellenőrzés](vegso-ellenorzes.md) része.

### Bekapcsolás előtt

A felvétel személyes adat. A MIDAS a technikai feltételeket adja; ezeket az ügyféllel előre, írásban kell rögzíteni:

- a felvétel **célja és jogalapja**. A felhasználó gombnyomása a távsegítést engedélyezi, önmagában nem jogalap a felvételre;
- a megőrzés ideje, és hogy ki nézheti meg;
- a felhasználók tájékoztatása.

### Hogyan működik?

1. Az ügyfél **Adatmegőrzés** kártyáján a „Távsegítés felvételei” 1 és 365 nap közé állítható (`policy.manage`, friss passkey). A 0 azt jelenti, hogy nem készülhet felvétel.
2. A technikus a kérésnél bejelöli a felvételt. Ehhez `remote.record` jog kell.
3. A felhasználó ablaka külön kiírja, hogy a képernyőről felvétel készül. Elutasításkor nincs se munkamenet, se felvétel.
4. A munkamenet alatt a felhasználó sávjának címe és a technikus nézője is jelzi, hogy a felvétel készül vagy szünetel.
5. A munkamenet után a gép feltölti a felvételt. Az **Audit** oldal **Felvételek** kártyáján nézhető meg.

Hang, billentyűleütés és vágólap nem kerül a felvételbe.

### Mi marad ki belőle?

A gép másodpercenként négyszer nézi meg, látszik-e hitelesítési felület. A felvétel szünetel, amikor:

- a **biztonságos asztal** látszik: UAC, bejelentkezés, zárolás. Ezt a képet a felvevő meg sem kapja;
- a Windows jelszó- vagy PIN-kérő ablaka van nyitva;
- bármelyik ablakban **látható jelszómező** van a szokásos Windows-vezérlők közül;
- a **kurzor jelszómezőben áll** böngészőben vagy más programban, amely ezt a kisegítő felületen jelzi;
- az előtérben rendszergazdai jogú ablak van, amelybe a felhasználó programja nem láthat bele;
- az ellenőrzés másfél másodperce nem adott választ.

**A már összegyűlt kép is kimarad.** Minden kép három másodpercig vár a memóriában, és csak akkor kerül lemezre, ha az ellenőrzés utána is tisztának találta a képernyőt. Felismeréskor a várakozó képek elvesznek, így a felismerés előtti pillanatok sem maradnak meg. Ugyanezért a munkamenet utolsó három másodperce mindig hiányzik.

**Amit nem ismer fel:** a jelszót, amely olvasható szövegként látszik egy dokumentumban, jegyzetben, terminálban vagy csevegésben; a jelszómezőt olyan programban, amely nem jelzi, hogy az; és a böngésző jelszómezőjét, amíg a kurzor nincs benne (ott a begépelt jelek pontok). Egyéb érzékeny adatot, például személyi adatot vagy banki oldalt nem keres.

### Hol nem készülhet felvétel?

Ahol a kizárás nem biztosítható, ott a szerver el is utasítja: felügyelet nélküli munkamenetben, Linuxon, a [gyorssegítségnél](gyorssegitseg.md) és régebbi agentnél.

### Tárolás és hozzáférés

- **A gépen:** csak rendszergazdának olvasható mappában vár, amíg a szerver át nem vette; közben új távsegítés alatt a feltöltés szünetel. Egy munkamenet legfeljebb 1 GiB, az összes várakozó legfeljebb 4 GiB. Áramszünet után a megmaradt rész is feltöltődik, „megszakadt” jelzéssel.
- **A szerveren:** a `recordings` mappában, darabonként titkosítva, a szerver hitelesítési kulcsából képzett kulccsal. Megváltoztatott, levágott vagy felcserélt darab nem játszható le. Ügyfelenként legfeljebb 100 GiB (`MIDAS_RECORDING_TOTAL_MIB`); ha megtelt, az új felvétel a gépen vár.
- A szerver csak olyan felvételt fogad el, amelynek a munkamenetét ő maga engedélyezte.
- **Megtekintés:** `recording.read`, friss passkey; minden megnyitott rész auditbejegyzés.
- **Törlés:** `recording.manage`, friss passkey, vagy magától a megőrzési idő végén. Rövidebb időre állítva a régiek is hamarabb törlődnek; hosszabbra állítva a korábbi felvétel az eredeti határidejével marad. A 0 nem törli a meglévőket, azok a saját idejükkel járnak le.
- **A mentésben a film nincs benne.** Visszaállítás után a lista megmarad, a kép nem.

### Ellenőrzés

- Egységtesztek: a várakozó kép eldobása, a néma ellenőrzés, a részek határa, a jelszómező felismerése, a megszakadt felvétel, a titkosított darabok.
- A valódi Windows-kódolóval készült felvételt a Windows saját olvasója képkockánként visszaolvassa.
- Adatbázis-próba valódi agentkapcsolattal: szabály, kérés, feltöltés, megtekintés, idegen és jog nélküli kezelő, lejárat, törlés és a napló.

## English

MIDAS-092 · A customer can ask that remote support may be recorded as pictures. **It is off by default.** It has not been tried yet with an installed agent in a real session; that is part of the [final verification](vegso-ellenorzes.md#english).

### Before turning it on

A recording is personal data. MIDAS provides the technical conditions; agree on these with the customer beforehand, in writing:

- the **purpose and legal basis** of recording. The user's click allows remote support; by itself it is no legal basis for a recording;
- how long recordings are kept and who may watch them;
- how users are informed.

### How does it work?

1. On the customer's **Data retention** card, “Recordings of remote support” can be set between 1 and 365 days (`policy.manage`, fresh passkey). 0 means that no recordings can be made.
2. The technician ticks recording in the request. That needs the right `remote.record`.
3. The user's window says separately that the screen is recorded. Declining means neither a session nor a recording.
4. During the session the title of the user's bar and the technician's viewer both say whether the recording runs or is paused.
5. After the session the device uploads the recording. It can be watched on the **Recordings** card of the **Audit** page.

Sound, keystrokes and the clipboard are not part of the recording.

### What is left out?

Four times a second the device looks whether a sign-in surface is shown. Recording pauses when:

- the **secure desktop** shows: UAC, sign-in, lock screen. The recorder never even receives that picture;
- a Windows prompt for a password or PIN is open;
- any window has a **visible password field** made of the usual Windows controls;
- the **cursor is in a password field** of a browser or another program that says so through the accessibility interface;
- a window with administrator rights is in front, which the user's program cannot look into;
- the check has given no answer for one and a half seconds.

**Pictures already gathered are left out too.** Every picture waits in memory for three seconds and reaches the disk only if the check found the screen clean after that time as well. On recognition the waiting pictures are lost, so the moments before it are not kept either. For the same reason the last three seconds of a session are always missing.

**What it does not recognise:** a password shown as readable text in a document, note, terminal or chat; a password field in a program that does not say it is one; and a browser's password field while the cursor is elsewhere (typed characters show as dots there). It does not look for other sensitive data, such as personal records or a banking page.

### Where can no recording be made?

Where leaving things out cannot be guaranteed, the server refuses it: in unattended sessions, on Linux, in [quick support](gyorssegitseg.md#english) and with older agents.

### Storage and access

- **On the device** it waits in a folder only administrators can read until the server has taken it; the upload pauses during another remote support session. One session can take 1 GiB, all waiting ones together 4 GiB. After a power failure what was kept is uploaded too, marked as cut off.
- **On the server** it is in the folder `recordings`, encrypted piece by piece with a key derived from the server's authentication key. A piece that was changed, cut or exchanged cannot be played. The limit is 100 GiB for each customer (`MIDAS_RECORDING_TOTAL_MIB`); when it is full, new recordings wait on the device.
- The server only accepts recordings of sessions it allowed itself.
- **Watching:** `recording.read`, fresh passkey; every part that is opened is an audit entry.
- **Deleting:** `recording.manage`, fresh passkey, or by itself at the end of the retention time. With a shorter time older recordings go sooner too; with a longer one an earlier recording keeps its original end. 0 does not delete existing recordings; they expire in their own time.
- **Backups do not contain the films.** After a restore the list stays, the pictures do not.

### Verification

- Unit tests: throwing away waiting pictures, a silent check, the borders of parts, recognising a password field, a recording cut off, encrypted pieces.
- A recording made with the real Windows encoder is read back picture by picture by Windows' own reader.
- Database trial with a real agent connection: rule, request, upload, watching, foreign operators and those without the right, expiry, deletion and the log.
