# Gyorssegítség telepítés nélkül / Quick support without installation

[English](#english)

## Magyar

MIDAS-090 · Olyan Windows-gépekhez, amelyeken nincs MIDAS-agent. **Valódi felhasználóval, más gépen még nem próbáltuk ki**; a [végső ellenőrzés](vegso-ellenorzes.md) része.

### Menete

1. A technikus az Eszközök oldal **Gyorssegítség** kártyájáról megadja a címet: `https://<szerver>/quick/windows`.
2. A felhasználó letölti és elindítja a programot. Telepíteni nem kell, rendszergazdai jog sem kell. Az ablakban nagy számokkal megjelenik egy kilencjegyű kód, alatta a szerver neve.
3. A technikus beírja a kódot, és megnyílik a gép Távsegítség lapja. Onnan minden úgy megy, mint [telepített agentnél](tavsegitesi-felhatalmazas.md): kérés, a felhasználó döntése, majd a munkamenet a Befejezés gombbal.
4. A felhasználó bezárja a programot, és minden megszűnik.

A kezelőnek a gépre `remote.view` és `remote.control` jog kell a választott ügyfélnél.

### Mit tud, és mit nem?

- Látja és vezérli a felhasználó asztalát, a felhasználó saját jogaival. Vágólap és fájlátvitel külön kérhető.
- **Rendszergazdai mód és UAC nincs.** Amíg egy rendszergazdai engedélykérés látszik, a technikus képe szünetel. Ezt az ablak előre kiírja.
- Nincs felügyelet nélküli hozzáférés, szkript, terminál, leltár és riasztás.
- Csak Windowsra készül. Linux-asztalhoz az [asztali csomag](linux-tavsegites.md) való.

### Mi védi?

- **A kód önmagában semmire sem jogosít.** Csak bejelentkezett kezelő használhatja, egyszer, tíz percen belül. Tíz perc alatt kezelőnként 20 próbálkozás lehetséges; egy hálózatból egyszerre 10 kód kérhető, összesen 500.
- **A felhasználó dönt.** A program felvétele után is külön ablak kérdezi meg, mielőtt a technikus bármit látna.
- **Semmi nem marad a gépen.** A kulcs és a tanúsítvány csak a program memóriájában van. A letöltött fájlt a felhasználó törölheti.
- **Magától véget ér:** a program bezárásakor azonnal; ha szó nélkül eltűnik, két perc után; mindenképp nyolc óra múlva. A szerver ilyenkor visszavonja a tanúsítványt.
- **Napló:** a felvétel (`quick.claim`) és a vége (`quick.end`, okkal) az ügyfél auditnaplójában marad, a távsegítés szokásos bejegyzéseivel együtt.
- **Megtévesztés ellen** a program kiírja, melyik szerverhez tartozik, és figyelmeztet, hogy a kódot csak ismert személynek adja meg. Egy csaló saját szervert is üzemeltethet; ezt a program nem tudja megakadályozni.

### Üzembe helyezés

- A szervertelepítő a funkciót magától bekapcsolja (`MIDAS_QUICK_AGENTS`). Saját, nem nyilvános tanúsítványkiadónál nem, mert egy idegen gép nem bízik meg benne.
- A [kiadásból](kiadas.md) töltsd le a `midas-quick-<verzió>.exe` fájlt, és tedd a szerverre `midas-quick.exe` néven:
  - Linux: `/var/lib/midas/quick/`, a `midas` felhasználónak olvashatóan;
  - Windows: `%ProgramData%\MIDAS\server\data\quick\`.
- Amíg nincs ott, a letöltési cím „nem található” választ ad. Újraindítás nem kell.
- **Aláírás nélkül a Windows figyelmeztet**, és a felhasználók nagy része ott megáll. A [kódaláírás](kodalairas.md) itt gyakorlatilag kötelező.
- A szerver a fájlt a saját nevével adja ki (`midas-support_<szerver>.exe`); a program ebből tudja, hova forduljon. Átnevezés után új letöltést kér.

### Ellenőrzés

Adatbázis-próba: rossz, idegen, lejárt és már felhasznált kód, a tanúsítvány kiadása és visszavonása, a program bezárása, eltűnése és a nyolc óra, a korlátok és a napló. Egységteszt: a fájlnév, az ablak szövegei, és hogy a program csak a saját asztalát és csak normál segítséget kínál.

Windowson a teljes út kipróbálható a valódi programokkal, a letöltéstől a visszavonásig: `python .github/scripts/quick-trial.py` (előtte kiadási fordítás kell). A próba a képet nem nézi; azt külön teszt ellenőrzi ott, ahol a Windows képet ad az asztalról.

## English

MIDAS-090 · For Windows computers without the MIDAS agent. **Not yet tried with a real user on another computer**; part of the [final verification](vegso-ellenorzes.md#english).

### How it goes

1. From the **Quick support** card of the Devices page the technician passes on the address: `https://<server>/quick/windows`.
2. The user downloads and starts the program. Nothing is installed and no administrator rights are needed. The window shows a nine-digit code in large figures, with the name of the server below.
3. The technician types the code, and the Support tab of the device opens. From there everything goes as with an [installed agent](tavsegitesi-felhatalmazas.md#english): request, the user's decision, then the session with its End button.
4. The user closes the program, and everything is gone.

The operator needs the rights `remote.view` and `remote.control` for the device at the chosen customer.

### What can it do, and what not?

- It sees and controls the user's desktop with the user's own rights. Clipboard and file transfer can be asked for separately.
- **There is no administrative mode and no UAC.** While an administrator prompt is shown, the technician's picture pauses. The window says so beforehand.
- No unattended access, scripts, terminal, inventory or alerts.
- Windows only. A Linux desktop has its [desktop package](linux-tavsegites.md#english).

### What protects it?

- **The code alone grants nothing.** Only a signed-in operator can use it, once, within ten minutes. An operator can try 20 codes in ten minutes; one network can have 10 codes at a time, and 500 exist altogether.
- **The user decides.** After the program was taken in, a separate window still asks before the technician can see anything.
- **Nothing stays on the computer.** The key and the certificate exist only in the program's memory. The user can delete the downloaded file.
- **It ends by itself:** at once when the program is closed; after two minutes when it vanishes without a word; after eight hours in any case. The server then revokes the certificate.
- **Log:** taking in (`quick.claim`) and the end (`quick.end`, with the reason) stay in the customer's audit log, beside the usual entries of remote support.
- **Against deception** the program says which server it belongs to and warns to give the code only to somebody known. A fraudster can run a server of their own; the program cannot prevent that.

### Putting it into service

- The server's setup turns the function on by itself (`MIDAS_QUICK_AGENTS`), except with a private certificate authority, which a stranger's computer does not trust.
- Take `midas-quick-<version>.exe` from the [release](kiadas.md#english) and put it on the server as `midas-quick.exe`:
  - Linux: `/var/lib/midas/quick/`, readable for the user `midas`;
  - Windows: `%ProgramData%\MIDAS\server\data\quick\`.
- Until it is there, the download address answers “not found”. No restart is needed.
- **Without a signature Windows warns**, and most users stop there. [Code signing](kodalairas.md#english) is practically mandatory here.
- The server hands the file out under its own name (`midas-support_<server>.exe`), which tells the program where to ask. After renaming it asks for a new download.

### Verification

Database trial: wrong, foreign, expired and used codes, issuing and revoking the certificate, the program closed, vanished and after eight hours, the limits and the log. Unit tests: the file name, the texts of the window, and that the program offers only its own desktop and only ordinary help.

On Windows the whole way can be tried with the real programs, from the download to the revocation: `python .github/scripts/quick-trial.py` (after a release build). It does not look at the picture; a separate test does, where Windows gives a picture of the desktop.
