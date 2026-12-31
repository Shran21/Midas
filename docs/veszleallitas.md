# Vészleállítás / Emergency stop

[English](#english)

## Magyar

2026. december 30. · MIDAS-082 · SEC-06

A vészleállítás gyanús tevékenységnél, például feltört technikusi fióknál egyetlen lépésben megállítja a MIDAS által indított műveleteket, és feloldásig semmi újat nem enged. Két hatóköre van: egy ügyfél, vagy a teljes platform.

### Használat

- **Egy ügyfél:** az **Áttekintés** oldalon, a **Vészleállítás** kártyán. Külön `emergency.stop` jog kell hozzá a teljes ügyfélre; alapból az adminisztrátor szerepben van benne.
- **Minden ügyfél:** a platformadminisztrátor az **Ügyfelek** oldalon.

Az indításhoz ok kell, passkey-megerősítés nem, hogy ne késleltesse a leállítást. A feloldás öt percen belüli passkey-belépést kér. Érvényes leállítás alatt az ügyfél minden oldalán piros sáv mutatja, ki, mikor és miért indította. Ha mindkét hatókörben van leállítás, mindkettőt fel kell oldani.

### Mi történik?

| Művelet | Leállításkor | Feloldás után |
| --- | --- | --- |
| Távsegítés, felügyelet nélküli elérés | azonnal véget ér | újra kérhető |
| [Gyorssegítség](gyorssegitseg.md) kódja | nem váltható be | tíz percen belül beváltható, később új kód kell |
| Terminál, fájlkezelő, folyamatok és szolgáltatások | bezárul, a benne futó program leáll | újra megnyitható |
| Futó szkript | leáll a gyermekfolyamataival együtt | újra kell indítani |
| Függő vagy bejelentett újraindítás | visszavonva | újra kell kérni |
| Tartományba léptetés, amelynek csomagja még nem ért célba | visszavonva | újra kell kérni |
| Ütemezett szkript, automatikus javítás, jóváhagyott frissítés | vár, „vészleállítás van érvényben” jelzéssel | folytatódik, ha a határideje még nem járt le |
| Már elkezdett frissítés- vagy csomagtelepítés | végigfut | az eredménye beérkezik |

Az elkezdett telepítést a MIDAS nem szakítja meg, mert félbehagyva sérült rendszert hagyna. A már átvett tartományi csomag sem vonható vissza; a következő újraindítás megmutatja az eredményét.

Tovább működik a megfigyelés, a riasztás, a leltár, az audit, a gépek visszavonása és minden lemondás.

### Hogyan biztosított?

- Minden gépen végzett művelethez aláírt engedély kell, és mindegyik ugyanazon az aláírón megy át. A leállítás itt tilt, ezért olyan művelet sem indulhat, amelyet a tiltás előtt kértek.
- Az engedélyek egy adott kapcsolathoz kötöttek. A leállítás a futó műveletek lezárása után lecseréli a hatókör összes gépének kapcsolatát, így a kiadott, de fel nem használt engedélyek érvénytelenek. A gépek néhány másodpercen belül visszatérnek.
- Az állapot az adatbázisban van. A szerver újraindítása nem oldja fel: az első gép kapcsolódása előtt betöltődik.
- Az indítás, a feloldás és minden lezárt művelet auditba kerül. A platformszintű leállítás a platformnaplóban van.

A vészleállítás a MIDAS műveleteit állítja meg. Más eszközzel vagy a gépen már futó kártevővel szemben nem véd; ahhoz a gépet a hálózatról is le kell választani. A gyanús technikus munkameneteit és tagságát a [hozzáféréseknél](jogosultsagok.md) kell letiltani, a gyanús gépet pedig visszavonni.

### API

| Végpont | Feladat |
| --- | --- |
| `GET /api/tenants/{id}/emergency-stop` | az ügyfélre érvényes leállítások |
| `POST` ugyanott, `{"reason": "…"}` | indítás; a válasz megadja, hány művelet ért véget |
| `DELETE` ugyanott | feloldás |
| `/api/platform/emergency-stop` | ugyanez minden ügyfélre |

Leállítás alatt az indító kérések `423` választ kapnak `emergency_stop` hibakóddal. Az auditban: `emergency.stop`, `emergency.lift`.

## English

December 30, 2026 · MIDAS-082 · SEC-06

On suspicious activity, such as a broken-into technician account, the emergency stop halts everything MIDAS started in a single step and lets nothing new begin until it is lifted. It has two scopes: one customer, or the whole platform.

### Use

- **One customer:** on the **Overview** page, on the **Emergency stop** card. It needs the separate `emergency.stop` permission for the whole customer; by default the administrator role has it.
- **Every customer:** a platform administrator on the **Customers** page.

Starting needs a reason but no passkey confirmation, so that nothing delays it. Lifting asks for a passkey sign-in from the last five minutes. While a stop is in force, a red banner on every page of the customer shows who started it, when and why. When both scopes are stopped, both have to be lifted.

### What happens?

| Operation | On the stop | After lifting |
| --- | --- | --- |
| Remote support, unattended access | ends at once | can be requested again |
| Code of [quick support](gyorssegitseg.md#english) | cannot be used | can be used within its ten minutes; later a new one is needed |
| Terminal, file manager, processes and services | closes, and the program running in it ends | can be opened again |
| Running script | ends together with its child processes | has to be started again |
| Pending or announced restart | withdrawn | has to be requested again |
| Domain join whose package has not arrived yet | withdrawn | has to be requested again |
| Scheduled script, automatic remediation, approved update | waits, saying that an emergency stop is in force | goes on if its time has not run out |
| Update or package installation that has begun | runs to its end | its result arrives |

MIDAS does not break off an installation that has begun, because that would leave a damaged system. A domain package the device has already taken cannot be withdrawn either; the next restart shows its result.

Monitoring, alerts, the inventory, the audit, revoking devices and every cancellation go on.

### How is it ensured?

- Every operation on a device needs a signed grant, and all of them pass the same signer. The stop refuses there, so even an operation requested before the stop cannot begin.
- Grants are bound to one connection. After ending what runs, the stop replaces the connection of every device in its scope, which voids grants that were issued but not used. The devices are back within a few seconds.
- The state is in the database. Restarting the server does not lift it: it is loaded before the first device connects.
- Starting, lifting and every operation that was ended go into the audit. A stop of the whole platform is in the platform log.

The emergency stop halts the operations of MIDAS. It does not protect against other tools or malware already running on a device; for that the device also has to be taken off the network. Disable a suspicious technician's sessions and membership under [access](jogosultsagok.md#english), and revoke a suspicious device.

### API

| Endpoint | Purpose |
| --- | --- |
| `GET /api/tenants/{id}/emergency-stop` | the stops in force for the customer |
| `POST` to the same, `{"reason": "…"}` | start; the answer says how many operations ended |
| `DELETE` on the same | lift |
| `/api/platform/emergency-stop` | the same for every customer |

During a stop, requests that would start something receive `423` with the error code `emergency_stop`. In the audit: `emergency.stop`, `emergency.lift`.
