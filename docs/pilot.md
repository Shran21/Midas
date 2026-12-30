# Pilot / Pilot

[English](#english)

## Magyar

MIDAS-086 · A pilot menete a belépési feltételektől a lezárásig. **A pilot még nem indult el.**

### Mikor indulhat?

Mind kell; egy hiányzó sor is megállítja az indulást.

| Feltétel | Bizonyíték |
| --- | --- |
| Tíz vegyes tesztgép egy hétig megbízhatóan jelent | elfogadott [jegyzőkönyv](meresek/tesztflotta.md) |
| Független biztonsági vizsgálat kész, a kritikus és magas találatok javítva és újrapróbálva | [vizsgálati jegyzőkönyv](fenyegetesmodell.md#a-független-vizsgálónak) |
| Az ügyfél adatkezelési lapja kitöltve, a szerződés és a dolgozói tájékoztató jóváhagyva | [aláírt lap](adatkezeles.md#kitöltendő-lap-a-pilothoz) |
| A pilotban szereplő rendszerek és funkciók kézi próbája sikeres | [végső ellenőrzés](vegso-ellenorzes.md), [támogatási mátrix](tamogatas.md) |
| Saját kiadói kulccsal és tanúsítvánnyal aláírt kiadás | [kiadás](kiadas.md) |
| Visszaállítási próba a pilot szerverével, másik gépen | [mentés](mentes.md) |

### Szereplők

Induláskor írd fel név szerint, telefonszámmal: projektgazda, ügyeletes technikus és helyettese, az ügyfél kapcsolattartója, az ügyfél adatvédelmi felelőse. Mondd meg, melyik időszakban ki érhető el, és ki állíthatja le a pilotot (a projektgazda és az ügyfél is).

### Bevezetés

1. **Szerver.** Telepítés [Linuxra](telepites-linux.md) vagy [Windowsra](telepites-windows.md), nyilvános névvel. `midas-setup check` hibátlan.
2. **Mentés és napló.** Napi [mentés](mentes.md) másik gépre, a helyreállító kulcs a szerveren kívül; külső [ellenőrzőpont](audit.md#külső-ellenőrzőpontok) olyan helyre, ahol a szerver nem törölhet.
3. **Kezelők.** Mindenkinek saját fiók és passkey, a második platformadminisztrátor is. A helyreállító kódok zárt helyen. A technikus csak a szükséges [szerepet](jogosultsagok.md) kapja.
4. **Ügyfél.** Telephelyek, eszközcsoportok, [karbantartási ablakok](karbantartas.md), [megőrzés](adatkezeles.md), [riasztási csatorna](riasztasok.md), amelyet valaki tényleg olvas. Próbariasztás megérkezett.
5. **Első öt gép.** Az ügyfél saját tesztgépei, köztük egy szerver. Az agent funkcióit (szkript, terminál, fájlok, frissítés, távsegítés) gépenként csak akkor kapcsold be, ha az ügyfél kérte.
6. **Egy munkanap szünet.** Ha nincs nyitott hiba, jöhet a többi gép, naponta legfeljebb az állomány negyede.
7. **Az agent frissítési köre.** Az első öt gép a „tesztgép”, a következő negyed a „pilot” [körbe](agentfrissites.md) kerül; a többi az utolsóban marad.
8. **Vészleállítás próbája** az első öt gépen, az ügyfél tudtával: [leállítás és feloldás](veszleallitas.md).

### Napi és heti teendők

| Mikor | Mit? |
| --- | --- |
| Munkanaponként | Nyitott riasztások; offline gépek, amelyeknek működniük kellene; a mentés és az ellenőrzőpont állapota a panelen |
| Hetente | [Jegyzőkönyv](#jegyzőkönyv) a hétről; incidensnapló átnézése az ügyféllel; hozzáférések átnézése; frissítések jóváhagyása |
| Egyszer a hónapban | Visszaállítási próba másik gépen; a külső ellenőrzőpont ellenőrzése |

### Mi számít incidensnek?

- **1. szint:** jogosulatlan hozzáférés vagy művelet; másik ügyfél adatának megjelenése; adatvesztés; jóváhagyás nélküli távsegítés; olyan művelet, amely egy ügyfélgépet használhatatlanná tesz. A teendő azonnal [vészleállítás](veszleallitas.md), értesítés, a pilot áll.
- **2. szint:** a szerver 15 percnél tovább nem érhető el; a gépek több mint 10%-a egyszerre válik elérhetetlenné a MIDAS hibájából; hibás automatikus művelet; sikertelen mentés két egymást követő napon.
- **3. szint:** egy gép vagy funkció hibája, amelynek van megkerülő módja.

Az **incidensmentes hónap** 30 egymást követő nap 1. és 2. szintű incidens nélkül. 1. vagy 2. szintű incidens után a javítás újrapróbálásától a 30 nap elölről kezdődik. A 3. szintű hiba nem indítja újra, de a naplóba kerül. Ezeket a határokat az ügyféllel induláskor kell elfogadni.

### Incidensnapló

| Kezdet, vége (időzónával) | Szint | Érintett gépek | Mi történt? | Ok | Javítás (commit) | Újrapróba | Lezárta |
| --- | --- | --- | --- | --- | --- | --- | --- |
| | | | | | | | |

Személyes adat, jelszó, kulcs és képernyőkép ne kerüljön a naplóba. Biztonsági hibát ne nyilvános issue-ban jelents, hanem [privát bejelentésben](../SECURITY.md). Az adatvédelmi incidens 72 órás határidejéről az [adatkezelési leírás](adatkezeles.md) szól.

### Visszalépés

A pilot bármikor leállítható az ügyfél gépeinek károsodása nélkül: a MIDAS az ügyfél meglévő eszközei mellett működik, azokat a pilot alatt ne távolítsd el.

1. Vészleállítás az ügyfélre.
2. Az agentek eltávolítása a gépek saját programlistájából vagy csomagkezelőjével; a gép tartományi tagsága, programjai és frissítései maradnak.
3. Az ügyfél adatainak [kiadása, majd törlése](adatkezeles.md), ha kéri.

### Jegyzőkönyv

A szerver összeállítja a gépek adatait:

```sh
midas-setup customer report --id <azonosító> --from 2027-02-01 --days 7 --output jegyzokonyv.md
```

Gépenként tartalmazza a rendszert, az agent verzióját, az elérhető időt, az öt percnél hosszabb kieséseket, a hiányzó méréseket, az utolsó leltárt és állapotjelentést, a riasztásokat és a sikertelen műveleteket. A kiesés okát, a tervezett leállást, a hibák javítását és a döntést neked kell beírnod: a szerver ezeket nem tudhatja.

### Lezárás

A hónap végén csatold: a négy heti és egy havi jegyzőkönyvet, az incidensnaplót, a visszaállítási próba eredményét, az ügyfél írásos értékelését és a projektgazda döntését. Ezek kellenek a [MIDAS-087](https://github.com/Shran21/Midas/issues/88) fáziszáráshoz.

## English

MIDAS-086 · The course of the pilot from its entry conditions to its closing. **The pilot has not started yet.**

### When may it start?

All of these are needed; one missing row stops the start.

| Condition | Evidence |
| --- | --- |
| Ten mixed test devices report reliably for a week | accepted [record](meresek/tesztflotta.md#english) |
| Independent security review finished, critical and high findings fixed and tried again | [review report](fenyegetesmodell.md#for-the-independent-reviewer) |
| The customer's data handling sheet filled in, the contract and the notice to employees approved | [signed sheet](adatkezeles.md#sheet-to-fill-in-for-the-pilot) |
| Manual trials of the systems and functions in the pilot succeeded | [final verification](vegso-ellenorzes.md#english), [support matrix](tamogatas.md#english) |
| A release signed with your own publisher key and certificate | [release](kiadas.md#english) |
| A restoration trial of the pilot's server on another machine | [backup](mentes.md#english) |

### People

At the start write down names and phone numbers: project owner, technician on call and their deputy, the customer's contact, the customer's data protection officer. State who can be reached when, and who may stop the pilot (the project owner and the customer both can).

### Introduction

1. **Server.** Installation on [Linux](telepites-linux.md#english) or [Windows](telepites-windows.md#english) with a public name. `midas-setup check` finds nothing.
2. **Backup and log.** A daily [backup](mentes.md#english) to another machine, the recovery key away from the server; outside [checkpoints](audit.md#external-checkpoints) in a place where the server cannot delete.
3. **Operators.** Everybody has their own account and passkey, including a second platform administrator. Recovery codes are locked away. A technician gets only the needed [role](jogosultsagok.md#english).
4. **Customer.** Sites, device groups, [maintenance windows](karbantartas.md#english), [retention](adatkezeles.md#english), and an [alert channel](riasztasok.md#english) that somebody really reads. A test alert arrived.
5. **First five devices.** The customer's own test devices, one server among them. Turn on the agent's functions (scripts, terminal, files, updates, remote support) device by device, and only when the customer asked for them.
6. **A working day's pause.** With no open defect, the other devices can follow, at most a quarter of them a day.
7. **Update ring of the agent.** The first five devices go into the “test” [ring](agentfrissites.md#english), the next quarter into “pilot”; the others stay in the last one.
8. **Trial of the emergency stop** on the first five devices, with the customer's knowledge: [stop and lift](veszleallitas.md#english).

### Daily and weekly work

| When | What? |
| --- | --- |
| Every working day | Open alerts; offline devices that should be running; state of the backup and the checkpoint in the panel |
| Every week | [Record](#record) of the week; going through the incident log with the customer; review of access; approving updates |
| Once a month | Restoration trial on another machine; check of the outside checkpoint |

### What counts as an incident?

- **Level 1:** unauthorised access or operation; another customer's data showing up; lost data; remote support without consent; an operation that makes a customer's device unusable. [Stop everything](veszleallitas.md#english) at once and tell the customer; the pilot pauses.
- **Level 2:** the server cannot be reached for more than 15 minutes; more than 10% of the devices become unreachable at once because of MIDAS; a wrong automatic operation; a failed backup on two days in a row.
- **Level 3:** a defect of one device or function that has a way around it.

A **month without incidents** is 30 days in a row without a level 1 or 2 incident. After one, the 30 days start again when the fix has been tried. A level 3 defect does not restart them but goes into the log. Agree on these limits with the customer at the start.

### Incident log

| Start, end (with time zone) | Level | Devices | What happened? | Cause | Fix (commit) | Retest | Closed by |
| --- | --- | --- | --- | --- | --- | --- | --- |
| | | | | | | | |

Keep personal data, passwords, keys and screenshots out of the log. Report a security defect [privately](../SECURITY.md#english), not in a public issue. The [data handling page](adatkezeles.md#english) covers the 72-hour deadline for a personal data breach.

### Way back

The pilot can be stopped at any time without harm to the customer's devices: MIDAS works beside the customer's existing tools, so do not remove those during the pilot.

1. Emergency stop for the customer.
2. Remove the agents through each device's own list of programs or package manager; domain membership, programs and updates of the device stay.
3. [Hand over and then delete](adatkezeles.md#english) the customer's data if they ask for it.

### Record

The server collects the data of the devices:

```sh
midas-setup customer report --id <number> --from 2027-02-01 --days 7 --language en --output record.md
```

For each device it has the system, the agent's version, the time it could be reached, outages of more than five minutes, missing measurements, the last inventory and health report, alerts and failed operations. You have to add the reason of an outage, planned downtime, fixes and the decision: the server cannot know them.

### Closing

At the end of the month attach: four weekly records and one for the month, the incident log, the result of the restoration trial, the customer's written assessment and the project owner's decision. [MIDAS-087](https://github.com/Shran21/Midas/issues/88) needs them for closing the phase.
