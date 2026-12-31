# Adatkezelés és megőrzés / Data handling and retention

[English](#english)

## Magyar

2026. december 30. · MIDAS-084 · SEC-02, SEC-06

Ez a leírás a pilot adatkezelésének alapja: ki miért felel, milyen adat hol és meddig van, ki látja, és mit kell az ügyféllel írásban rendezni. A műszaki tényeket a program jelenlegi állapota adja. A jogi besorolást és a szerződést az üzemeltetőnek és az ügyfélnek kell jogásszal vagy adatvédelmi tisztviselővel jóváhagynia; ez a leírás nem jogi tanács.

### Szerepek

| Szereplő | Szerep | Mire terjed ki |
| --- | --- | --- |
| Ügyfél, akinek a gépeit kezelik | adatkezelő | a gépei, dolgozói és címtára adatai |
| Üzemeltető, aki a szervert futtatja és a gépeket kezeli | adatfeldolgozó | ugyanez, az ügyfél írásos utasítása szerint |
| Üzemeltető | önálló adatkezelő | a saját kezelőinek fiókja, belépései és a platformnapló |
| Tárhely-, levelező-, Teams- vagy Slack-szolgáltató, mentési hely | további adatfeldolgozó | amit az üzemeltető vagy az ügyfél rábíz |
| A MIDAS fejlesztője | nincs szerepe | a szerver és az agent semmit nem küld neki |

Ha egy cég a saját gépeit kezeli a saját szerverén, ő az egyetlen adatkezelő, és nincs szükség adatfeldolgozói szerződésre.

### Mit tárol a szerver, és meddig?

A nap az esemény **befejezésétől** számít. A nyitott riasztás, a futó feladat és a jelenlegi állapot nem jár le.

| Adat | Mi lehet benne személyes? | Megőrzés | Ki látja? |
| --- | --- | --- | --- |
| Szkriptek kimenete | bármi, amit a szkript kiír | 30 nap (1–3650 között állítható) | `script.execute` |
| Lezárt futások, terminálok és háttéreszköz-munkamenetek, újraindítások, frissítések, tartományba léptetések, riasztások és értesítéseik, kapcsolatok | ki, mikor, melyik gépen; a használt fiók neve | 365 nap (30–3650 között állítható) | futás `script.execute`, terminál `terminal.execute`, újraindítás és frissítés `updates.manage`, tartomány `domain.join`, riasztás `monitor.read`, kapcsolat `device.read` |
| [Felvétel a távsegítésről](felvetel.md) | bármi, ami a képernyőn látszott; ki segített, mikor, melyik gépen | alapból nem készül; 1–365 nap, amit az ügyfél megad | `recording.read`, minden megtekintés auditálva |
| Leltár, állapot, hiányzó frissítések | gépnév, helyi rendszergazdák neve | a gép kezelésének végéig, majd a lezárt előzmények ideje szerint | `device.read`, a frissítéseké `updates.manage` |
| Címtárból felderített gépek | gépnév, a legutóbbi belépés ideje | a címtárból való eltűnés után a lezárt előzmények ideje szerint | `directory.discover` |
| Terhelési adatok | nincs | percenként 30 nap, óránként 13 hónap | `monitor.read` |
| Az ügyfél auditnaplója | kezelő, időpont, forrás-IP, művelet, útvonal | az ügyfél törléséig | `audit.read` |
| Platformnapló | kezelő, belépések, forrás-IP | a szerver élettartama | platformadminisztrátor |
| Eszköz neve és azonosítója | a gépnév utalhat személyre | az ügyfél törléséig | `device.read` |
| Kezelők neve, bejelentkezési neve, passkey-e | név, gyakran e-mail-cím | a szerver élettartama | `access.manage`, platformadminisztrátor |
| Bejelentkezési próbák, böngésző-munkamenetek | lenyomat | a lejáratukig | senki |
| Riasztások címzettjei | e-mail-cím | amíg be van állítva | `policy.manage` |
| [Riportok](riportok.md) címzettjei és elküldött időszakai | e-mail-cím | a küldés leállításáig; az elküldött időszak a lezárt előzmények ideje szerint, de legalább 92 napig | `report.manage` |
| Kezelők értesített eszközei | böngésző és eszköz fajtája, titkosított cím | amíg a kezelő ki nem kapcsolja | a kezelő maga |
| Szerver saját naplója | hibák azonosítókkal | Windowson 6 × 10 MB, Linuxon a journald beállítása szerint | a szerver rendszergazdája |

Az adminisztrátor szerep minden jogot tartalmaz. A technikus az eszközadatokat látja, és távsegítést ad. A megfigyelő csak olvas. A naplót egyikük sem látja: [jogosultságok](jogosultsagok.md).

**Nem kerül tárolásra:** a távsegítés hangja és – külön szabály és kérés nélkül – a képe, a billentyűleütés, a vágólap, a terminálba írt és ott megjelent szöveg, az átvitt fájlok tartalma és a megadott jelszavak. A [felvétel](felvetel.md) alapból ki van kapcsolva; bekapcsolása előtt az ügyféllel rögzíteni kell a célját, a jogalapját és a megőrzését.

### A megőrzés beállítása

Az időket az ügyfél minden gépére egyszerre a panel **Adatmegőrzés** kártyáján lehet megadni, `policy.manage` joggal és friss passkey-jel. A módosítás auditbejegyzést kap. A szerver óránként töröl, ügyfelenként és fajtánként legfeljebb 5000 sort, így egy nagy lerövidítés több órára oszlik el. A törlés végleges. Amíg egy riasztás nyitott, az általa indított javítófuttatások megmaradnak, mert a szabály ezekből tudja, hányszor próbálkozott már.

A lejárt kimenetű futás megmarad: látszik, ki és mikor futtatta és mi lett az eredménye, a kimenet helyén pedig az, hogy a szerver törölte.

Az auditnaplónak **nincs** lejárata. Bejegyzései lánccal kapcsolódnak, és külső [ellenőrzőpontok](audit.md) védik őket; egy régi szakasz törlését nem lehetne megkülönböztetni a hamisítástól. Az üzemeltetőnek ezt a célhoz kötött, az ügyfélkapcsolat végéig tartó megőrzést kell indokolnia a nyilvántartásában.

### Ki kap adatot a szerveren kívül?

| Címzett | Mit kap | Mikor |
| --- | --- | --- |
| Levelezőszerver (SMTP) | a riasztás szövege, az ügyfél és a gép neve, a címzett címe | ha be van állítva |
| Teams, Slack | a riasztás szövege, az ügyfél és a gép neve | ha az ügyfélnek van ilyen csatornája |
| [Riport](riportok.md) címzettje, a levelezőszerveren át | az ügyfél gépeinek neve és adatai PDF-ben; kezelő és felhasználó neve nélkül | ha rendszeres küldés van beállítva |
| Google, Apple, Mozilla, Microsoft ([értesítés](ertesitesek.md)) | titkosított üzenet; látják, melyik eszköz mikor kapta | ha egy kezelő bekapcsolja a saját eszközén |
| Let’s Encrypt | a szerver nyilvános neve | ha a szerver onnan kér tanúsítványt |
| Mentési hely | a teljes adatbázis, titkosítva | naponta |
| Ellenőrzőpontok helye | ügyfélazonosítók, bejegyzésszámok és lenyomatok | alapbeállítással óránként |

A távsegítés közvetlenül a két gép között vagy az üzemeltető saját TURN-kiszolgálóján megy át, végig titkosítva.

### Ha egy ügyfél távozik

A szerveren, rendszergazdaként (Windowson emelt PowerShellben, `sudo` nélkül):

```bash
sudo midas-setup customer list
sudo midas-setup customer export --id <azonosító> --output /root/ugyfel.jsonl
sudo midas-setup customer delete --id <azonosító> --name "<pontos név>"
```

1. **Előtte** töröld az agentet az ügyfél gépeiről, vagy add át az eltávolítást az ügyfélnek. A törölt ügyfél agentje többé nem tud kapcsolódni, de a gépen marad.
2. Az `export` soronként egy JSON-objektumot ír: a táblát és a sort. A tárolt titkok (csatornák címe, csatlakozási csomag, beiratkozási kód) kimaradnak. A kezelőkről csak az azonosító és a név kerül bele. A fájlt csak rendszergazda olvashatja; biztonságos úton add át, majd töröld. A csomagtár telepítői a szerver `packages/<azonosító>` mappájában vannak. A [felvételek](felvetel.md) sincsenek benne: a szerveren titkosítva állnak, és csak a panelen, a törlés előtt nézhetők meg.
3. A `delete` a törlés idejére leállítja a szervert. Mindent egyszerre töröl, vagy hibánál semmit; a csomagok és a felvételek mappáját is. A platformnaplóban az azonosító, a bejegyzések száma és az utolsó lenyomat marad. **Nem vonható vissza.**
4. A mentésekben az adat a ritkításig megmarad: alapbeállítással legfeljebb nyolc hétig. A máshova tett példányokat külön kell törölni.
5. Ha a szervert egy törlés előtti mentésből állítják vissza, az ügyfél is visszatér. A törlést **meg kell ismételni**, ezért a törölt azonosítókat jegyezd fel a szerveren kívül.
6. Az ellenőrzőpontok összevetése `DELETED` sorral jelzi a törlést, és addig eltérésként kezeli, amíg az ellenőr a `--deleted <azonosító>` kapcsolóval el nem ismeri: [audit](audit.md).

### Érintetti kérések

Az érintett az adatkezelőhöz, vagyis az ügyfélhez fordul. Az üzemeltető így segít:

- **Hozzáférés, másolat:** az `export` fájlból a személy neve, fiókja vagy gépe szerint kiválogatott sorok. Más érintett adatát ki kell takarni.
- **Helyesbítés:** a leltár a gépről frissül, tehát a gépen kell javítani.
- **Törlés:** a megőrzési idő lerövidítése az ügyfél egészére hat. Egyetlen személy adatait kiválasztva törölni nem lehet; az auditnapló bejegyzései megmaradnak, ezt a válaszban indokolni kell.
- **Tiltakozás, korlátozás:** a gép visszavonása azonnal leállítja az adatgyűjtést.

### Alkalmazandó kötelezettségek

| Előírás | Teendő | Ki végzi |
| --- | --- | --- |
| [GDPR](https://eur-lex.europa.eu/eli/reg/2016/679/oj) 28. cikk | írásos adatfeldolgozói szerződés: tárgy, időtartam, adatfajták, további adatfeldolgozók, titoktartás, visszaadás vagy törlés, ellenőrzés | mindkettő |
| GDPR 6. és 13–14. cikk | jogalap és a dolgozók tájékoztatása | ügyfél |
| GDPR 30. cikk | adatkezelési, illetve adatfeldolgozói nyilvántartás | mindkettő |
| GDPR 32. cikk | a védelmi intézkedések felsorolása: titkosított kapcsolat, passkey, szerepkörök, ügyfélszigetelés, audit, titkosított mentés | üzemeltető |
| GDPR 33. cikk | az üzemeltető indokolatlan késedelem nélkül értesíti az ügyfelet; az ügyfél 72 órán belül jelent a hatóságnak, ha kell | mindkettő |
| GDPR 35. cikk | annak eldöntése és leírása, hogy kell-e hatásvizsgálat | ügyfél, az üzemeltető segítségével |
| [2012. évi I. törvény](https://njt.jog.gov.hu/jogszabaly/2012-1-00-00) 11/A. § | a dolgozó előzetes írásos tájékoztatása a technikai ellenőrzésről; csak a munkaviszonnyal összefüggő adatba lehet betekinteni | ügyfél |
| [2024. évi LXIX. törvény](https://njt.jog.gov.hu/jogszabaly/2024-69-00-00) | annak eldöntése, hogy az üzemeltető vagy az ügyfél a hatálya alá tartozik-e | mindkettő |

A kiberbiztonsági törvény a gépek távoli üzemeltetését és karbantartását a „kihelyezett (irányított) infokommunikációs szolgáltatás” fogalmába sorolja. A hatály a melléklettől és a mérettől is függ (középvállalkozás, 50 fő vagy 10 millió euró), és a hatóság kisebb szervezetet is kijelölhet. Ha az ügyfél a hatálya alá tartozik, a kötelezettségeit szerződésben továbbadhatja. A hivatkozott jogszabályszövegeket 2026. december 30-án ellenőriztük; a pilot előtt az akkor hatályosat kell megnézni.

### Kitöltendő lap a pilothoz

Az üzemeltető és az ügyfél a pilot (MIDAS-086) előtt együtt tölti ki, és mindketten aláírják. A kitöltött lapot ne tedd a nyilvános tárolóba.

| Kérdés | Válasz |
| --- | --- |
| Az ügyfél és az üzemeltető neve, kapcsolattartója, adatvédelmi tisztviselője | |
| Az adatkezelés célja és jogalapja | |
| Az érintettek köre és száma; van-e magáncélra is használt gép | |
| A gépek köre; mely funkciók vannak bekapcsolva (szkript, terminál, fájlkezelő, felügyelet nélküli hozzáférés) | |
| Ki láthatja az adatokat az üzemeltetőnél és az ügyfélnél | |
| Szkriptkimenet megőrzése (alapérték 30 nap) és indoka | |
| Lezárt előzmények megőrzése (alapérték 365 nap) és indoka | |
| Az auditnapló megőrzésének indoka | |
| A szerver, a mentés és az ellenőrzőpontok helye (ország, szolgáltató) | |
| További adatfeldolgozók; van-e adattovábbítás az EGT-n kívülre | |
| Incidens esetén kit, milyen módon és mennyi időn belül kell értesíteni | |
| Kell-e hatásvizsgálat; a döntés indoka | |
| A 2024. évi LXIX. törvény hatálya az üzemeltetőre és az ügyfélre | |
| A dolgozók tájékoztatásának módja és napja | |
| Adatátadás és törlés a szerződés végén: határidő, felelős | |
| Aláírás, dátum | |

### Ellenőrzés

- Az adatbázisos tesztcsomag valódi PostgreSQL-lel, két ügyféllel és több korú előzménnyel igazolja: mindkét ügyfélnél csak a saját idején túli sorok tűnnek el; a nyitott riasztás, a várakozó futás, az utolsó kapcsolatváltozás és az audit megmarad.
- Ugyanez a csomag exportál és töröl egy ügyfelet: az exportban nincs titok és más ügyfél adata; törlés után az azonosítója csak a platformnaplóban és a régi ellenőrzőpontokban fordul elő; a másik ügyfél adatai változatlanok.
- Az ellenőrzőpontok összevetése elismeri a rendben törölt ügyfelet, de `REMOVED` jelzést ad, ha a naplóját a törlés előtt megrövidítették.

### Ismert korlátok

- Egy személy vagy egy gép adatait külön nem lehet törölni.
- A kilépő kezelő fiókja [letiltható](jogosultsagok.md#adminisztráció), de a neve megmarad, mert a napló hivatkozik rá.
- A törlési parancs a szerveren fut; a panelen nincs ilyen gomb.

## English

December 30, 2026 · MIDAS-084 · SEC-02, SEC-06

This description is the basis of the pilot's data handling: who answers for what, which data is where and for how long, who sees it, and what has to be settled with the customer in writing. The technical facts come from the program as it is now. The legal classification and the contract have to be approved by the operator and the customer with a lawyer or data protection officer; this description is not legal advice.

### Roles

| Party | Role | What it covers |
| --- | --- | --- |
| Customer whose devices are managed | controller | the data of its devices, employees and directory |
| Operator who runs the server and manages the devices | processor | the same, on the customer's written instructions |
| Operator | controller in its own right | accounts and sign-ins of its own staff, and the platform log |
| Hosting, mail, Teams or Slack provider, place of the backups | further processor | what the operator or the customer entrusts to it |
| The developer of MIDAS | no role | the server and the agent send nothing there |

A company that manages its own devices on its own server is the only controller, and no processor contract is needed.

### What does the server store, and for how long?

Days count from the **end** of an event. An open alert, a running task and the present state do not expire.

| Data | What may be personal in it? | Kept for | Who sees it? |
| --- | --- | --- | --- |
| Output of scripts | anything the script prints | 30 days (1 to 3650 can be set) | `script.execute` |
| Finished runs, terminals and background tool sessions, restarts, updates, domain joins, alerts and their notifications, connections | who, when, on which device; the name of the account used | 365 days (30 to 3650 can be set) | runs `script.execute`, terminals `terminal.execute`, restarts and updates `updates.manage`, domain joins `domain.join`, alerts `monitor.read`, connections `device.read` |
| [Recording of remote support](felvetel.md#english) | anything shown on the screen; who helped, when, on which device | none are made by default; 1 to 365 days, as the customer sets | `recording.read`, every viewing is audited |
| Inventory, health, missing updates | device name, names of local administrators | until the device is no longer managed, then as long as finished history | `device.read`, updates `updates.manage` |
| Computers found in the directory | computer name, time of the last sign-in | after they disappear from the directory, as long as finished history | `directory.discover` |
| Load figures | nothing | 30 days by the minute, 13 months by the hour | `monitor.read` |
| The customer's audit log | operator, time, source address, action, path | until the customer is deleted | `audit.read` |
| Platform log | operator, sign-ins, source address | the life of the server | platform administrator |
| Name and number of a device | the name may point to a person | until the customer is deleted | `device.read` |
| Name, login and passkey of operators | name, often an email address | the life of the server | `access.manage`, platform administrator |
| Sign-in attempts, browser sessions | digests | until they expire | nobody |
| Recipients of alerts | email address | as long as they are set | `policy.manage` |
| Recipients of [reports](riportok.md#english) and the periods sent | email address | until the sending is stopped; a period sent, as long as closed history but at least 92 days | `report.manage` |
| Notified devices of operators | kind of browser and device, encrypted address | until the operator turns it off | the operator |
| The server's own log | errors with identifiers | 6 × 10 MB on Windows, as journald is set on Linux | the server's administrator |

The administrator role has every permission. Technicians see device data and give remote support. Observers only read. Neither of the two sees the log: [permissions](jogosultsagok.md#english).

**Never stored:** the sound of remote support and, without a separate rule and request, its picture, keystrokes, the clipboard, text typed or shown in a terminal, the contents of transferred files, and passwords that were entered. [Recording](felvetel.md#english) is off by default; before turning it on, agree with the customer on its purpose, legal basis and retention.

### Setting the retention

The times apply to all devices of a customer and are set on the panel's **Data retention** card, with the `policy.manage` permission and a fresh passkey. The change is audited. The server deletes every hour, at most 5000 rows of each kind for each customer, so a large cut is spread over several hours. Deletion is final. While an alert is open, the remediation runs it started stay, because the rule counts its attempts from them.

A run whose output has expired stays: it shows who ran it, when and how it ended, and in place of the output that the server deleted it.

The audit log does **not** expire. Its entries form a chain protected by outside [checkpoints](audit.md#external-checkpoints); deleting an old part could not be told apart from forgery. The operator has to justify this retention, bound to its purpose and to the end of the customer relationship, in its records.

### Who receives data outside the server?

| Recipient | What it gets | When |
| --- | --- | --- |
| Mail server (SMTP) | text of the alert, names of the customer and the device, the recipient's address | if it is set up |
| Teams, Slack | text of the alert, names of the customer and the device | if the customer has such a channel |
| Recipient of a [report](riportok.md#english), through the mail server | names and figures of the customer's devices as a PDF; no names of operators or users | when regular sending is set up |
| Google, Apple, Mozilla, Microsoft ([notifications](ertesitesek.md#english)) | an encrypted message; they see which device got it and when | when an operator turns it on for their own device |
| Let’s Encrypt | the server's public name | if the server gets its certificate there |
| Place of the backups | the whole database, encrypted | daily |
| Place of the checkpoints | customer numbers, entry counts and digests | hourly by default |

Remote support goes directly between the two devices or through the operator's own TURN server, encrypted all the way.

### When a customer leaves

On the server, as an administrator (on Windows in an elevated PowerShell, without `sudo`):

```bash
sudo midas-setup customer list
sudo midas-setup customer export --id <number> --output /root/customer.jsonl
sudo midas-setup customer delete --id <number> --name "<exact name>"
```

1. **Before that**, remove the agent from the customer's devices, or hand the removal over to the customer. The agent of a deleted customer can no longer connect but stays on the device.
2. `export` writes one JSON object a line: the table and the row. Stored secrets (addresses of channels, join packages, enrolment codes) are left out. Of operators it holds only number and name. Only administrators can read the file; hand it over safely, then delete it. The installers of the package library are in the server's `packages/<number>` folder. [Recordings](felvetel.md#english) are not in it either: they are encrypted on the server and can be watched only in the panel, before the deletion.
3. `delete` stops the server while it works. It deletes everything at once, or nothing if it fails; the folders of packages and recordings as well. The platform log keeps the number, the count of entries and the last digest. **It cannot be undone.**
4. The data stays in the backups until they are thinned out: at most eight weeks with the default settings. Copies taken elsewhere have to be deleted separately.
5. If the server is restored from a backup made before the deletion, the customer returns too. The deletion **has to be repeated**, so note the deleted numbers outside the server.
6. The comparison with the checkpoints shows the deletion in a `DELETED` line and treats it as a difference until the auditor acknowledges it with `--deleted <number>`: [audit](audit.md#external-checkpoints).

### Requests of data subjects

People turn to the controller, which is the customer. The operator helps like this:

- **Access, copy:** the rows of the `export` file picked by the person's name, account or device. Data of others has to be blacked out.
- **Rectification:** the inventory is refreshed from the device, so the correction is made there.
- **Erasure:** a shorter retention time affects the whole customer. The data of one person cannot be picked out and deleted; entries of the audit log stay, which the answer has to justify.
- **Objection, restriction:** revoking the device stops the collection at once.

### Applicable obligations

| Rule | What to do | Who does it |
| --- | --- | --- |
| [GDPR](https://eur-lex.europa.eu/eli/reg/2016/679/oj) Article 28 | written processor contract: subject, duration, kinds of data, further processors, confidentiality, return or deletion, audits | both |
| GDPR Articles 6 and 13–14 | legal basis and informing employees | customer |
| GDPR Article 30 | records of processing as controller and as processor | both |
| GDPR Article 32 | listing the safeguards: encrypted connections, passkeys, roles, separation of customers, audit, encrypted backups | operator |
| GDPR Article 33 | the operator tells the customer without undue delay; the customer reports to the authority within 72 hours if required | both |
| GDPR Article 35 | deciding and recording whether an impact assessment is needed | customer, helped by the operator |
| Hungarian [Act I of 2012](https://njt.jog.gov.hu/jogszabaly/2012-1-00-00) (Labour Code), Section 11/A | telling employees in writing beforehand about technical monitoring; only data related to the employment may be looked at | customer |
| Hungarian [Act LXIX of 2024](https://njt.jog.gov.hu/jogszabaly/2024-69-00-00) on cybersecurity | deciding whether the operator or the customer falls under it | both |

The cybersecurity act counts operating and maintaining devices remotely as a managed service. Whether it applies also depends on its annexes and on size (medium-sized enterprise, 50 people or 10 million euros), and the authority may designate smaller organisations as well. A customer that falls under it may pass its duties on by contract. The texts of the acts were checked on December 30, 2026; before the pilot, look at the version in force then.

### Sheet to fill in for the pilot

The operator and the customer fill it in together before the pilot (MIDAS-086), and both sign it. Do not put the filled-in sheet into the public repository.

| Question | Answer |
| --- | --- |
| Name, contact and data protection officer of the customer and the operator | |
| Purpose and legal basis of the processing | |
| Whose data, how many people; are there devices also used privately | |
| Which devices; which functions are on (scripts, terminal, file manager, unattended access) | |
| Who may see the data at the operator and at the customer | |
| Retention of script output (default 30 days) and its reason | |
| Retention of finished history (default 365 days) and its reason | |
| Reason for the retention of the audit log | |
| Where the server, the backups and the checkpoints are (country, provider) | |
| Further processors; is data transferred outside the EEA | |
| Whom to tell about an incident, how and how fast | |
| Is an impact assessment needed; reason for the decision | |
| Whether Act LXIX of 2024 applies to the operator and to the customer | |
| How and when employees were informed | |
| Handing over and deleting data at the end of the contract: deadline, who is responsible | |
| Signature, date | |

### Verification

- The database suite proves with real PostgreSQL, two customers and history of several ages: for each customer only the rows beyond its own time go; an open alert, a waiting run, the last change of a connection and the audit log stay.
- The same suite exports and deletes a customer: the export holds no secret and nothing of another customer; after the deletion its number occurs only in the platform log and in old checkpoints; the other customer's data is unchanged.
- The comparison with the checkpoints accepts a customer deleted in order, but reports `REMOVED` if its log was shortened before the deletion.

### Known limits

- The data of one person or one device cannot be deleted separately.
- The account of an operator who leaves can be [disabled](jogosultsagok.md#administration), but the name stays because the log refers to it.
- The deletion command runs on the server; the panel has no button for it.
