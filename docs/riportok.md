# Riportok / Reports

[English](#english)

## Magyar

MIDAS-095 · Az ügyfél gépeinek állapota egy időszakra, PDF-ben vagy táblázatban, kérésre vagy rendszeresen e-mailben. **Valódi postafiókba és képernyőolvasóval még nem próbáltuk ki**; a [végső ellenőrzés](vegso-ellenorzes.md) része.

### Kérésre

Az **Audit** oldal **Riport** kártyáján add meg az első és az utolsó napot (legfeljebb 92 nap), a nyelvet, majd:

- **PDF letöltése:** összesítés, riasztások okai, gépenkénti adatok és a leghosszabb kiesések. Címsorai és táblázatai képernyőolvasóhoz is jelölve vannak (PDF/UA-1).
- **Táblázat (CSV) letöltése:** gépenként egy sor, pontosvesszővel elválasztva, UTF-8 kódolással. Excelben közvetlenül megnyitható; a gépnevek képletként nem futnak le.

A napok a böngésző időzónája szerint kezdődnek. Az elérhetőség a gép első kapcsolatától számít. A kikapcsolt vagy alvó gép is kiesésnek látszik. A hiányzó frissítések száma a riport készítésekor érvényes, nem az időszak végén.

A riport gépneveket tartalmaz, kezelők vagy felhasználók nevét nem.

### Rendszeresen, e-mailben

Ugyanott, a **Rendszeres küldés e-mailben** részben: hetente vagy havonta, legfeljebb tíz címzettnek. Ügyfelenként húsz küldés állítható be.

- A riport az időszak utáni reggel **6 órakor** megy ki (hétfőn, illetve elsején), a beállító böngészőjének időzónája szerint. Az első a folyó hétről vagy hónapról szól.
- Egy időszakot minden címzett **egyszer** kap meg, akkor is, ha a szerver közben újraindul. Két ritka kivétel van: ha a szerver éppen a levél átadása közben áll le, vagy ha egy küldés előtti mentést állítasz vissza, a levél megismétlődhet.
- Ha a levelezőszerver nem érhető el, a szerver hatszor próbálja, egyre ritkábban. Utána a küldés „nem sikerült” állapotú; a riport kérésre ekkor is letölthető.
- Ha a szerver sokáig állt, a 62 napnál régebben esedékes riportok kimaradnak.
- Leállítás után a várakozó levél sem megy ki.

Levelezőszerver nélkül nem megy ki riport: a [riasztási e-mailek beállítása](riasztasok.md) érvényes erre is.

**A címzett a MIDAS-jogaitól függetlenül megkapja a riportot.** Ha valaki elhagyja a céget, a küldést állítsd le, és állítsd be újra nélküle.

### Jogok és adatkezelés

| Jog | Mire való? | Friss passkey |
| --- | --- | --- |
| `report.read` | riport készítése és letöltése | Nem |
| `report.manage` | küldések megtekintése, beállítása és leállítása | Beállításhoz és leállításhoz |

Mindkettő az egész ügyfélre kell. Alapból csak az adminisztrátor szerep tartalmazza. A készítés, a küldés és a beállítás változása az [auditnaplóba](audit.md) kerül.

A szerver a riportot nem tárolja, csak azt, hogy melyik időszakot kinek küldte el. Ez a lezárt előzmények idejéig, de legalább 92 napig marad meg.

### Ellenőrzés

Adatbázis-próba két ügyféllel: mindkettő csak a saját gépeit látja, idegen ügyfél riportja nem kérhető. A próba a kész PDF-et visszaolvassa, a levelet pedig utánzott levelezőszerver fogadja: kiesés utáni újraküldés, ismétlés kizárása, leállítás. Külön tesztek: ékezetek, hosszú és képletnek látszó gépnevek, több oldalas táblázat.

## English

MIDAS-095 · The state of a customer's devices over a time, as a PDF or a table, on request or regularly by email. **It has not been tried with a real mailbox and a screen reader yet**; that is part of the [final verification](vegso-ellenorzes.md#english).

### On request

On the **Report** card of the **Audit** page give the first and the last day (92 days at most) and the language, then:

- **Download PDF:** a summary, the causes of alerts, figures for each device and the longest outages. Its headings and tables are marked for screen readers too (PDF/UA-1).
- **Download table (CSV):** one line for each device, separated by semicolons, in UTF-8. Excel opens it directly; device names do not run as formulas.

Days begin in the time zone of the browser. Reachability counts from the first contact of a device. A device that is off or asleep shows as an outage. The number of missing updates is the one when the report is made, not at the end of the time.

The report has names of devices, not of operators or users.

### Regularly, by email

In the same place, under **Sent regularly by email**: every week or month, to ten recipients at most. A customer can have twenty of these.

- The report goes out at **6 in the morning** after the period (on Monday or on the first), in the time zone of the browser it was set up in. The first one covers the running week or month.
- Every recipient gets a period **once**, even if the server restarts meanwhile. There are two rare exceptions: when the server stops just while handing over the message, or when a backup from before the sending is restored, the message can be repeated.
- When the mail server cannot be reached, the server tries six times, less and less often. After that it shows as “failed”; the report can still be downloaded on request.
- When the server was off for long, reports due more than 62 days ago are left out.
- Once stopped, not even a waiting message goes out.

No report goes out without a mail server: the [settings of alert emails](riasztasok.md#english) are used here too.

**A recipient gets the report regardless of any MIDAS rights.** When somebody leaves the company, stop the sending and set it up again without them.

### Rights and data handling

| Right | What is it for? | Fresh passkey |
| --- | --- | --- |
| `report.read` | making and downloading a report | No |
| `report.manage` | seeing, setting up and stopping what is sent | For setting up and stopping |

Both are needed for the whole customer. By default only the administrator role has them. Making, sending and changes of what is sent go to the [audit log](audit.md#english).

The server does not store the report, only which period it sent to whom. That is kept as long as closed history, but at least 92 days.

### Verification

Database trial with two customers: each sees its own devices only, and a report of the other one cannot be asked for. The trial reads the finished PDF back, and a stand-in mail server takes the message: sending again after an outage, no repetition, stopping. Separate tests: accents, long device names and ones that look like formulas, a table over several pages.
