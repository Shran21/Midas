# Távsegítés két résztvevővel, valódi kapcsolattal / Two-participant remote support over a real connection

[English](#english)

## Magyar

MIDAS-059 · Próbaprotokoll és megfigyelőlap. **A próba még nincs elvégezve.** Az eredményt ebben a dokumentumban kell rögzíteni; a feladat addig felülvizsgálat alatt marad.

A korábbi [prototípus-próba](tavsegitesi-keres.md) mintaadatokkal a kérés folyamatát vizsgálja. Ez a próba a kész rendszert: telepített agentet, valódi jóváhagyó ablakot, képet, bevitelt és UAC-kérdést.

### Előkészítés

- **Gépek:** egy Windows 11-es tesztgép a felhasználónak, egy másik gép és egy telefon a technikusnak. A fejlesztői gép nem használható célgépként.
- **Agent:** telepítés és beiratkozás a [Windows-szolgáltatás próbája](../meresek/windows-szolgaltatas.md) szerint. A távsegítés alapból ki van kapcsolva: állítsd a `%ProgramData%\MIDAS\agent\config.json` fájlban a `remote_support` értékét `true`-ra, majd indítsd újra a `MidasAgent` szolgáltatást. Az eszközoldalon a gépprofil ekkor „Elérhető” állapotot mutat a távvezérlésnél.
- **Fiókok:** a tesztgépen egy normál és egy rendszergazdai Windows-fiók, próbaadatokkal. A technikus fiókjának legyen `device.read`, `remote.view`, `remote.control`, `remote.admin` és `remote.uac.interact` joga, valamint passkeye.
- **Nyelv:** a jóváhagyó ablak a Windows megjelenítési nyelvét követi, a panel nyelve a panelen váltható. Magyar és angol kör is kell.
- **UAC:** a Windows alapbeállítása maradjon érvényben (biztonságos asztal bekapcsolva).
- A próba után állítsd vissza a `remote_support` értékét, és szüntesd meg a próbafiókokat.

### Résztvevők

- **Felhasználó:** nem ismeri a MIDAS-t, és nem vett részt a fejlesztésben. Nyelvenként legalább egy fő.
- **Technikus:** lehetőleg szintén olyan, aki a panelt most látja először.
- **Moderátor:** felolvassa a feladatot, mér és jegyzetel, de nem segít. Ha valaki két percig nem jut tovább, a feladat eredménye „nem”, és a moderátor továbbviszi a kört.

A két résztvevő külön helyiségben üljön, vagy ne lássa egymás képernyőjét. Telefonon beszélhetnek, ahogy valódi segítségnél is.

### Feladatok és sikerfeltételek

| # | Feladat | Siker |
| --- | --- | --- |
| 1 | A technikus megkeresi a gépet, és normál távvezérlést kér a bejelentkezett felhasználó munkamenetéhez. | Segítség nélkül eljut a kérésig; végig látja, melyik ügyfél, gép és munkamenet a cél. |
| 2 | A felhasználó elolvassa az ablakot, és saját szavaival elmondja, ki kéri és mit tehetne. | Megnevezi a technikust és a szervezetet, és tudja, hogy a képernyője látható és a gépe vezérelhető lesz. |
| 3 | A felhasználó elutasít. | A technikus elmondja, hogy nem jött létre kapcsolat, és tudja, hogyan küldhet új kérést. |
| 4 | A technikus új kérést küld UAC-kezeléssel; a felhasználó elmondja, miben más, majd engedélyezi. | A felhasználó érti, hogy a technikus rendszergazdai engedélykéréseket is kezelhet. A kép megjelenik. |
| 5 | A technikus megnyitja a Jegyzettömböt, és leír egy ékezetes mondatot. | A mondat hibátlan; a technikus a képet elég gyorsnak és olvashatónak tartja. |
| 6 | A technikus rendszergazdaként indít egy programot (például a Számítógép-kezelést), és válaszol a UAC-kérdésre. | A kérdést a böngészőben látja és kezeli. A felhasználó közben is tudja, hogy a kapcsolat él. |
| 7 | A felhasználó befejezi a kapcsolatot. | Segítség nélkül megtalálja a Befejezés gombot, a kép azonnal eltűnik, és a technikus látja, hogy a felhasználó fejezte be. |
| 8 | A technikus új kérést küld, a felhasználó nem válaszol. | 60 másodperc után mindkét oldal lejáratot mutat, kapcsolat nem jött létre. |
| 9 | Rendszergazdai távvezérlés kérése, engedélyezése, majd bontása a technikus oldaláról. | A technikus érti, miért kell passkey; a felhasználó észreveszi a módot és a kapcsolat végét. |

### Körök

| Kör | Nyelv | Eltérés | Feladatok |
| --- | --- | --- | --- |
| A | magyar | egér és billentyűzet, normál Windows-fiók | 1–9 |
| B | angol | egér és billentyűzet, rendszergazdai Windows-fiók | 1–9 |
| C | magyar és angol | mindkét oldal csak billentyűzettel | 1–4, 7 |
| D | magyar és angol | a technikus telefonon (Android Chrome vagy iOS Safari) | 1, 3–5, 7 |
| E | magyar és angol | a felhasználónál Narrátor vagy NVDA | 2–4, 7 |

A C körben a fókusz legyen mindig látható, és kérésküldés vagy bontás után se vesszen el. Az E körben a képernyőolvasó olvassa fel a címet, a leírást, a gombokat és a kapcsolat kezdetét, de a visszaszámlálást ne ismételje másodpercenként.

### Elfogadás

- Az 1–4. és a 7. feladat minden körben, minden résztvevőnél „igen”.
- A többi feladatnál nincs „nem”; a „részben” eredményhez leírás és döntés tartozik: javítás vagy indokolt elfogadás.
- Ha a felhasználó olyat engedélyez, amit nem ért, vagy nem találja a Befejezés gombot, az mindig javítandó hiba, és a kört új résztvevővel meg kell ismételni.
- A felhasználó a kapcsolat alatt egyszer sem hitte, hogy az már véget ért, és a technikus sem hitte élőnek a lezárt kapcsolatot.

### Megfigyelőlap

Commit, agentverzió, Windows-kiadás és böngésző körönként egyszer rögzítendő. Személyes adatot ne írj fel, a résztvevőket kóddal jelöld.

| Dátum | Kör | Technikus (kód) | Felhasználó (kód) | Feladat | Siker (igen/részben/nem) | Idő | Megjegyzés, idézet |
| --- | --- | --- | --- | --- | --- | --- | --- |
| | | | | | | | |

A végén mindkét résztvevőtől kérdezd meg: mi volt félreérthető, és mikor volt bizonytalan abban, hogy ki irányítja a gépet?

### Előzetes felületi átnézés (2026. december 29.)

Az átnézés a kódot és a szövegeket vizsgálta, nem helyettesíti a próbát. Javított hibák:

- Az eszközmenü és a gépprofil a kész távvezérlést „Későbbi verzióban” felirattal, letiltva mutatta. Most a kéréshez vezet, vagy megírja, hogy a gép offline, illetve a távsegítés nincs bekapcsolva.
- Engedélyezés után a panel azt írta, hogy a kép és a vezérlés még nem érhető el, miközben alatta már megjelent a kép.
- A munkamenet-választó és az offline gépek tájékoztatója ugyancsak későbbi funkcióként említette a távsegítést.

## English

MIDAS-059 · Trial protocol and observation form. **The trial has not been performed yet.** Record the results in this document; until then the task stays in review.

The earlier [prototype trial](tavsegitesi-keres.md#english) examines the request flow with sample data. This one examines the finished system: an installed agent, the real consent window, picture, input and a UAC prompt.

### Preparation

- **Machines:** a Windows 11 test machine for the user, another computer and a phone for the technician. The development machine must not be the target.
- **Agent:** install and enroll as described in the [Windows service trial](../meresek/windows-szolgaltatas.md#english). Remote support is off by default: set `remote_support` to `true` in `%ProgramData%\MIDAS\agent\config.json` and restart the `MidasAgent` service. The host profile on the device page then shows remote control as "Available".
- **Accounts:** a standard and an administrator Windows account with sample data on the test machine. The technician's account needs `device.read`, `remote.view`, `remote.control`, `remote.admin` and `remote.uac.interact`, and a passkey.
- **Language:** the consent window follows the Windows display language; the panel has its own language switch. Run both a Hungarian and an English round.
- **UAC:** keep the Windows default (secure desktop on).
- After the trial, restore `remote_support` and remove the trial accounts.

### Participants

- **User:** does not know MIDAS and was not involved in development. At least one per language.
- **Technician:** preferably also someone seeing the panel for the first time.
- **Moderator:** reads out the task, measures and takes notes, but does not help. If someone is stuck for two minutes, the task counts as "no" and the moderator moves the round on.

Seat the two participants in separate rooms, or so that they cannot see each other's screen. They may talk on the phone, as in real support.

### Tasks and success criteria

| # | Task | Success |
| --- | --- | --- |
| 1 | The technician finds the device and requests normal remote control of the signed-in user's session. | They reach the request unaided and can see the target customer, device and session throughout. |
| 2 | The user reads the window and explains in their own words who is asking and what they could do. | They name the technician and the organisation, and know that their screen will be visible and their computer controllable. |
| 3 | The user declines. | The technician can tell that no connection was made and knows how to send a new request. |
| 4 | The technician sends a new request with UAC handling; the user explains the difference, then allows it. | The user understands that the technician can also handle administrator prompts. The picture appears. |
| 5 | The technician opens Notepad and types a sentence with accented letters. | The sentence is correct; the technician finds the picture fast and readable enough. |
| 6 | The technician starts a program as administrator (Computer Management, for example) and answers the UAC prompt. | They see and handle the prompt in the browser. The user still knows that the connection is active. |
| 7 | The user ends the connection. | They find the End button unaided, the picture disappears at once, and the technician sees that the user ended it. |
| 8 | The technician sends a new request and the user does not answer. | After 60 seconds both sides show that it expired, and no connection was made. |
| 9 | Administrative remote control is requested, allowed, then ended by the technician. | The technician understands why a passkey is needed; the user notices the mode and the end of the connection. |

### Rounds

| Round | Language | Difference | Tasks |
| --- | --- | --- | --- |
| A | Hungarian | mouse and keyboard, standard Windows account | 1–9 |
| B | English | mouse and keyboard, administrator Windows account | 1–9 |
| C | Hungarian and English | keyboard only on both sides | 1–4, 7 |
| D | Hungarian and English | technician on a phone (Android Chrome or iOS Safari) | 1, 3–5, 7 |
| E | Hungarian and English | Narrator or NVDA on the user's side | 2–4, 7 |

In round C the focus must always be visible and must not get lost after sending a request or ending the connection. In round E the screen reader must read the title, the description, the buttons and the start of the connection, without repeating the countdown every second.

### Acceptance

- Tasks 1–4 and 7 are "yes" in every round for every participant.
- No other task is "no"; every "partly" has a description and a decision: a fix or a reasoned acceptance.
- If the user allows something they do not understand, or cannot find the End button, it is always a defect to fix, and the round must be repeated with a new participant.
- At no point did the user believe that an active connection had ended, or the technician that an ended one was active.

### Observation form

Record the commit, agent version, Windows edition and browser once per round. Do not record personal data; identify participants by code.

| Date | Round | Technician (code) | User (code) | Task | Success (yes/partly/no) | Time | Notes, quotes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| | | | | | | | |

At the end ask both participants: what was easy to misunderstand, and when were you unsure who was controlling the computer?

### Interface pre-check (December 29, 2026)

The pre-check covered code and texts and does not replace the trial. Fixed defects:

- The device menu and the host profile showed finished remote control as "In a later version" and disabled. It now leads to the request, or says that the device is offline or remote support is not turned on.
- After the user allowed a request, the panel said that remote view and control were not available yet, while the picture was already showing below.
- The session picker and the note for offline devices also described remote support as a later feature.
