# Jogosultságkezelés / Authorization

[English](#english)

## Magyar

A `midas_server::authorization::Authorizer` belső szolgáltatás aktuális böngészős munkamenet, ügyfél, célgép és kért művelet alapján dönt. Alapállapotban minden tiltott. A modul még nem indít távoli műveletet és nem állít ki aláírt felhatalmazást. A jogosultságváltozások és a távvezérlési döntések [auditba](audit.md) kerülnek. Az adminisztrációs API és a webpanel hozzáférés-kezelése az alábbiak szerint működik; a [szerveres unattended szabályzat](felugyelet-nelkuli-hozzaferes.md) külön leírja az új konfigurációs és munkamenet-döntési réteget.

### Szerepek és hatókör

| Szerep | Alapengedélyek |
| --- | --- |
| Observer | Eszközadatok és monitorozás olvasása |
| Technician | Az Observer jogai, továbbá normál képernyőmegtekintés és vezérlés |
| Administrator | Az engedélykatalógus összes művelete, a hozzárendelt ügyfélen és hatókörön belül |

Az Administrator sem léphet át másik ügyfélhez kifejezett tagság és hozzárendelés nélkül. A kiemelt műveleteknél ugyanúgy friss passkey kell, és az egyedi tiltás rá is érvényes. A beépített szerepeket és engedélyeiket a futtatófiók adatbázisszinten sem írhatja át; változtatásuk migrációhoz tartozik.

Az egyedi szerepek engedő és tiltó szabályokat tartalmazhatnak. A szerep neve egyedi, kis- és nagybetűtől függetlenül, ezért beépített szerep neve sem használható újra. A szerepdefiníciók platformszintűek; a hozzárendelés mindig ügyfélhez tartozik. Globális szerep módosítása nem következik automatikusan egy ügyfél `access.manage` jogából: a későbbi adminisztrációs rétegnek ehhez külön platformszintű felhatalmazást kell megkövetelnie.

A tagság, szerephozzárendelés és felhasználói felülbírálás ügyfél-RLS alatt áll. A hatókör teljes ügyfél, egy telephely, egy eszközcsoport vagy egy gép lehet. A telephelyet és csoporttagságot a szerver a tényleges eszközleltárból olvassa; a kliens nem állíthatja magáról, hogy másik csoportba tartozó gépet kezel. Az összetett idegen kulcsok a hatókörhöz is megőrzik az ügyfélhatárt.

Minden alkalmazható tiltás elsőbbséget élvez minden engedéllyel szemben. Például egy teljes ügyfélre szóló `remote.control` tiltást nem ír felül a gépre megadott engedély; egy csoporthoz rendelt tiltó szerepet sem kerül meg az Administrator szerep. Célgép nélküli döntés a teljes ügyfélre szól: ehhez ügyfélszintű engedély kell, és bármely szűkebb hatókörű tiltás is elutasítja. A `remote.*` engedélyek mindig konkrét célgépet igényelnek. Kikapcsolt szerep engedései megszűnnek, tiltásai viszont érvényben maradnak; a tiltás a hozzárendelés törlésével szüntethető meg. Ha egy engedélyhez nincs alkalmazható megadás, a kérés elutasított. Ismeretlen engedély és wildcard nem használható.

A munkamenet első ellenőrzése után a döntés új adatbázis-állapotból, egy következetes, csak olvasható tranzakcióban készül, amely a munkamenetet is újraellenőrzi. A kért engedélyeket közös lekérdezés értékeli ki; nincs háttérben futó jogosultság-polling vagy elavuló engedélycache. Egy hozzárendelés törlése, csoporttagság változása, szerep kikapcsolása vagy ügyféltagság letiltása a következő döntésben érvényesül. Az adatbázis-kapcsolat ellenőrzése minden ügyfélhez kötött tábla kényszerített RLS-ét megköveteli.

### Ügyfélkörnyezet

A `tenants` a munkamenet technikusának engedélyezett tagságait listázza. Ehhez egy tranzakción belüli technikuskörnyezet csak olvasásra látja a saját tagságait és azok ügyfeleinek nevét; más ügyféladathoz, íráshoz vagy más technikus tagságához nem ad hozzáférést. A környezetet csak ellenőrzött munkamenet állítja be, és a kapcsolat visszaadásakor törlődik.

A `tenant_context` az ügyfél nevét és azokat az engedélyeket adja vissza, amelyekre bármely hatókörben van megadás, és nincs ügyfélszintű tiltás. Ez csak a navigációt igazítja; minden művelet saját, aktuális jogosultság-ellenőrzést kap. Nem tag, letiltott tag és ismeretlen ügyfél ugyanazt a választ kapja.

### Adminisztráció

A platformadminisztrátor a globális technikusidentitás külön jelzője; csak megbízható beállítás (később az első beállítás) adhatja meg, önkiszolgáló módon nem szerezhető. Új ügyfelet hozhat létre, amelynek ő lesz engedélyezett tagja és teljes körű Administratorja, valamint új technikusfiókot, egyszeri kezdeti helyreállító kódokkal. A kódokat csak a létrehozási válasz tartalmazza; az adatbázis csak lenyomatot tárol, az audit pedig titok nélkül rögzíti a létrehozást.

Az ügyfélszintű `access.manage` joggal rendelkező kezelő a tagokat listázhatja, létező technikust pontos felhasználónévvel vehet fel, tagságot engedélyezhet vagy letilthat, szerepet és egyedi engedélyt vagy tiltást rendelhet ügyfél-, telephely-, csoport- vagy géphatókörrel, és telephelyet hozhat létre. Minden változáshoz öt percen belüli passkey-belépés, CSRF-token és ugyanabban a tranzakcióban írt auditbejegyzés kell. A beállítások megtekintéséhez nem kell friss passkey.

Jogosultság nem bővíthető a kezelő saját köre fölé: szerep vagy engedély adásához, tiltás eltávolításához és korábbi jogokkal rendelkező tag újraengedélyezéséhez a kezelőnek az érintett engedélyekkel az egész ügyfélben rendelkeznie kell; ellenkező esetben `escalation_denied` a válasz. Tiltás hozzáadása és jog elvétele mindig megengedett. Nem tag, ismeretlen ügyfél, ismeretlen felhasználónév és nem létező elem egységesen `not_found`. A globális szerepdefiníciók továbbra is csak belső beállítással módosíthatók.

A `…` az `/api/tenants/{id}` rövidítése. A táblázat minden bejelentkezést kérő végpontot tartalmaz; a `boundaries` tesztcsomag mindegyiket végigpróbálja.

| Szükséges jog | `GET` | Friss passkey-jel | Passkey-frissítés nélkül |
| --- | --- | --- | --- |
| bejelentkezés | `/api/session`, `/api/sessions`, `/api/tenants`, `/api/roles`, `/api/account/push` | – | `DELETE …/devices/{device}/remote-requests/{request}`, `DELETE /api/sessions/{id}`, `POST /api/account/passkeys/start`, `POST /api/account/passkeys/finish`, `POST /api/session/logout`, `POST /api/account/push`, `POST /api/account/push/{subscription}/test`, `DELETE /api/account/push/{subscription}` |
| tagság az ügyfélnél | `…`, `…/devices`, `…/emergency-stop` | – | – |
| `access.manage` | `…/members`, `…/sites`, `…/groups`, `…/unattended-policy` | `PUT …/unattended-policy`, `PUT …/devices/{device}/unattended-policy`, `POST …/sites`, `POST …/groups`, `PUT …/groups/{group}/devices/{device}`, `DELETE …/groups/{group}/devices/{device}`, `POST …/members`, `PUT …/members/{operator}`, `POST …/assignments`, `DELETE …/assignments/{assignment}`, `POST …/overrides`, `DELETE …/overrides/{rule}` | – |
| `device.enroll` | `…/devices/pending`, `…/devices/decisions` | `POST …/enrollment-tokens`, `POST …/devices/{device}/approve`, `POST …/devices/{device}/reject`, `POST …/devices/{device}/revoke` | – |
| `remote.view` és `remote.control` | – | `POST …/quick` | – |
| `package.manage` vagy `updates.manage` | `…/packages` | – | – |
| `updates.manage` | `…/patches`, `…/devices/{device}/patches`, `…/devices/{device}/restarts` | `PUT …/patches/{update}/{revision}/{level}/{scope}`, `DELETE …/patches/{update}/{revision}/{level}/{scope}`, `POST …/devices/{device}/restarts` | `DELETE …/devices/{device}/restarts/{restart}` |
| `policy.manage` | `…/maintenance-windows`, `…/policies`, `…/alert-channels`, `…/alert-recipients` | `PUT …/maintenance-windows/{level}/{scope}`, `DELETE …/maintenance-windows/{level}/{scope}`, `PUT …/policies/{level}/{scope}/{key}`, `DELETE …/policies/{level}/{scope}/{key}`, `PUT …/alert-recipients`, `POST …/alert-channels`, `POST …/alert-channels/{channel}/test`, `DELETE …/alert-channels/{channel}` | – |
| `monitor.read` | `…/alerts`, `…/alerts/open`, `…/devices/{device}/metrics`, `…/devices/{device}/alerts` | – | `POST …/devices/{device}/refresh` |
| `script.execute` | `…/remediations`, `…/devices/{device}/scripts`, `…/devices/{device}/script-runs`, `…/devices/{device}/script-runs/{run}` | `POST …/devices/{device}/script-runs`, `POST …/script-jobs`, `POST …/remediations`, `PUT …/remediations/{rule}` | `DELETE …/devices/{device}/script-runs/{run}`, `DELETE …/script-jobs/{job}`, `DELETE …/remediations/{rule}` |
| `script.manage` vagy `script.execute` | `…/script-jobs`, `…/scripts`, `…/scripts/{script}`, `…/scripts/{script}/versions/{version}` | – | – |
| `directory.discover` | `…/directory-connector`, `…/directory/computers` | `PUT …/directory-connector` | – |
| `audit.read` | – | – | `POST …/audit/search`, `POST …/audit/verify` |
| `recording.read` | `…/recordings` | `POST …/recordings/{recording}/parts/{part}` | – |
| `recording.manage` | – | `DELETE …/recordings/{recording}` | – |
| `report.read` | – | – | `POST …/reports` |
| `report.manage` | `…/report-schedules` | `POST …/report-schedules`, `DELETE …/report-schedules/{schedule}` | – |
| `access.manage` | `…/directory-groups` | `POST …/directory-groups`, `DELETE …/directory-groups/{mapping}` | – |
| `device.read` | `…/devices/{device}`, `…/devices/{device}/inventory`, `…/devices/{device}/health`, `…/devices/{device}/policy`, `…/devices/{device}/maintenance`, `…/devices/{device}/unattended-policy` | – | – |
| `terminal.execute` | `…/devices/{device}/terminals` | – | `DELETE …/devices/{device}/terminals/{terminal}` |
| `domain.join` | `…/devices/{device}/domain-join` | `POST …/devices/{device}/domain-join/units`, `POST …/devices/{device}/domain-join`, `POST …/devices/{device}/domain-join/start` | `DELETE …/devices/{device}/domain-join/{join}` |
| `device.read` és `remote.view` | – | – | `POST …/devices/{device}/remote-sessions` |
| `device.read` és `remote.view` és `remote.control` | – | – | `POST …/devices/{device}/remote-requests` |
| `remote.view` | `…/devices/{device}/remote-requests/{request}` | – | – |
| `remote.control` | `…/devices/{device}/remote-requests/{request}/ice`, `…/devices/{device}/remote-requests/{request}/chat/{after}` | – | `POST …/devices/{device}/remote-requests/{request}/media`, `POST …/devices/{device}/remote-requests/{request}/chat` |
| `device.read` és `remote.view` és `remote.control` és `remote.unattended` | – | `POST …/devices/{device}/unattended-check`, `POST …/devices/{device}/unattended-requests` | – |
| `package.manage` | – | `POST …/packages`, `POST …/packages/{package}`, `DELETE …/packages/{package}` | `PUT …/packages/{package}/parts/{part}` |
| `alert.acknowledge` | – | – | `POST …/alerts/{alert}/acknowledge` |
| `script.manage` | – | `POST …/scripts`, `POST …/scripts/{script}/versions`, `PUT …/scripts/{script}` | – |
| `emergency.stop` | – | `DELETE …/emergency-stop` | `POST …/emergency-stop` |
| platformadminisztrátor | `/api/platform/emergency-stop`, `/api/platform/backup`, `/api/platform/operators`, `/api/platform/providers`, `/api/platform/agent-releases` | `POST /api/platform/providers`, `PUT /api/platform/providers/{provider}/secret`, `DELETE /api/platform/providers/{provider}`, `PUT /api/platform/operators/{operator}`, `POST /api/platform/operators/{operator}/recovery`, `POST /api/platform/agent-releases`, `POST /api/platform/agent-releases/{version}/stage`, `POST /api/admin/tenants`, `POST /api/admin/operators`, `DELETE /api/platform/emergency-stop` | `POST /api/platform/audit/search`, `POST /api/platform/audit/verify`, `PUT /api/platform/agent-releases/{version}/{platform}/parts/{part}`, `POST /api/platform/emergency-stop` |

A webpanel Hozzáférés nézete a tagokat, szerepeket, szabályokat és telephelyeket kezeli; a platformadminisztrátor Ügyfelek nézete új ügyfelet és technikust hoz létre, a kódokat egyszer mutatja meg.

Ugyanitt a **Kezelői fiókok** kártya más fiókjáról dönt, friss passkey-jel és auditálva:

- **Letiltás:** a fiók minden munkamenete, távsegítése és terminálja azonnal véget ér, a platformadmin-joga megszűnik, ütemezett munkái nem indulnak el. Az ügyfeleknél lévő szerepei megmaradnak, de hatástalanok, amíg a fiókot újra nem engedélyezik.
- **Platformadmin-jog** megadása és elvétele. A saját fiókján senki sem változtathat, így egy adminisztrátor mindig marad.
- **Új helyreállító kódok** elveszett passkey után; a régi kódok és munkamenetek érvényüket vesztik, a passkey-ek választásra törlődnek. Címtárból érkező fiók nem kaphat kódot, mert azzal megkerülhető volna a címtár.

### Engedélyek

| Azonosító | Művelet | Friss passkey |
| --- | --- | --- |
| `device.read` | Eszközadatok megtekintése | Nem |
| `device.enroll` | Agentbeiratkozás: token, jóváhagyás, elutasítás, visszavonás | Igen |
| `monitor.read` | Monitorozási adatok megtekintése | Nem |
| `remote.view` | Képernyő megtekintése | Nem |
| `remote.control` | Normál távoli bevitel | Nem |
| `remote.admin` | Rendszergazdai távvezérlési mód | Igen |
| `remote.uac.interact` | Windows UAC kezelése bármelyik módban | Igen |
| `remote.unattended` | Felügyelet nélküli szerveres kérés | Igen |
| `remote.clipboard` | Szöveges vágólap mindkét irányban, távsegítés közben | Nem |
| `remote.files.upload` | Fájlküldés a célgépre, távsegítés közben | Igen |
| `remote.files.download` | Fájlletöltés a célgépről, távsegítés közben | Igen |
| `remote.audio` | A gép hangjának hallgatása távsegítés közben | Nem |
| `remote.record` | [Felvétel](felvetel.md) készítése távsegítésről, ha az ügyfél szabálya engedi | Nem |
| `recording.read` | Felvételek megtekintése | Igen |
| `recording.manage` | Felvételek törlése | Igen |
| `report.read` | [Riport](riportok.md) készítése | Nem |
| `report.manage` | Riportok rendszeres küldése | Igen |
| `terminal.execute` | Háttérterminál | Igen |
| `files.read` | Háttér-fájlolvasás | Nem |
| `files.write` | Háttér-fájlmódosítás | Igen |
| `system.manage` | [Folyamatok és szolgáltatások](hattereszkozok.md) kezelése | Igen |
| `script.execute` | Szkriptfuttatás | Igen |
| `script.manage` | Szkriptek írása és archiválása a könyvtárban | Igen |
| `package.manage` | [Telepítőcsomagok](csomagok.md) feltöltése és archiválása | Igen |
| `updates.manage` | Frissítések kezelése | Igen |
| `domain.join` | Tartományba léptetés | Igen |
| `directory.discover` | Címtár-connector kijelölése és felderítés | Igen |
| `access.manage` | Ügyfélhez tartozó hozzáférés kezelése | Igen |
| `policy.manage` | Ügyfél-, telephely- és csoportszabályzatok kezelése | Igen |
| `alert.acknowledge` | Riasztás nyugtázása | Nem |
| `audit.read` | Ügyfélhez tartozó audit olvasása | Nem |
| `emergency.stop` | [Vészleállítás](veszleallitas.md) a teljes ügyfélre | Csak a feloldáshoz |

A frissesség jelenleg legfeljebb ötperces, ellenőrzött passkey-belépést jelent. TOTP vagy helyreállító kód nem teljesíti, még Administrator szereppel sem. A munkamenet aktuális állapota és a hitelesítők verziója is érvényes kell legyen. A későbbi, konkrét művelethez kötött újbóli megerősítés és a rövid életű végrehajtási felhatalmazás nem része ennek a modulnak.

### Távvezérlési kérés

A `check_remote_request` egy célgéphez ellenőrzi a kérés indításának jogosultsági előfeltételeit:

1. Mindig kell `device.read`, `remote.view` és `remote.control`.
2. A rendszergazdai módhoz hozzáadódik `remote.admin`.
3. Az UAC kérése külön `remote.uac.interact` jogot igényel, normál módban is. Csak Windows-célgépnél értelmezett.
4. A felügyelet nélküli kéréshez `remote.unattended`, szerver típusú célgép, valamint az ügyfél és a konkrét gép `unattended_enabled` beállítása is kell. Mindkét kapcsoló alapból hamis.
5. A felügyelt és a felügyelet nélküli kérés `transfer` része külön kérheti a vágólapot (`remote.clipboard`), a fájlküldést (`remote.files.upload`), a fájlletöltést (`remote.files.download`), a gép hangját (`remote.audio`), felügyelt kérésnél pedig a felvételt (`remote.record`). Alapból egyik sincs bekapcsolva. A kért részek bekerülnek az aláírt felhatalmazásba és a helyi jóváhagyó ablakba. A munkamenet minden megújításakor és a kép indításakor ugyanezek a jogok újra ellenőrzésre kerülnek (MIDAS-055). A beépített Technikus szerep egyiket sem kapja meg; az Administrator mindet.

Ugyanezek a gép- és szabályzatfeltételek az `authorize` hívásra is vonatkoznak, ha az önmagában `remote.uac.interact` vagy `remote.unattended` jogot kér. Az eredmény csak jogosultsági döntés. Nem bizonyítja, hogy nincs helyi felhasználó, és nem helyettesíti a cél OS-munkamenet hitelesített azonosítását, a beleegyezést, az indoklást, a lejáratot, az auditot vagy az agent által ellenőrzött felhatalmazást. Ezek nélkül az eredmény nem használható kép, bevitel, UAC vagy háttérparancs indítására. Normál kapcsolatban az UAC-jog nem változtatja át a felhasználó Windows-fiókját rendszergazdává.

### Belső adminisztráció és tesztek

A `set_membership`, `create_role`, `assign_role`, `override_permission`, `remove_assignment` és `remove_override` megbízható belső beállítási műveletek. Meghívásuk önmagában nem jogosítja fel a hívót. A végrehajtót a hívó adja meg, a változás és az auditbejegyzés egy tranzakcióban jön létre. Későbbi HTTP-bekötésük előtt megfelelő adminisztratív engedély, friss hitelesítés és CSRF-védelem szükséges. Egy tiltás eltávolítása is jogosultságbővítés lehet. Nincs automatikus első adminisztrátor vagy minden ügyfélre kiterjedő megkerülés.

A `just test-database` valódi PostgreSQL-en és valódi szoftveres WebAuthn-aláírással ellenőrzi a szerepeket, egyedi szabályokat, a tiltási elsőbbséget, ügyfél/telephely/csoport/gép szűrést, azonos gépazonosító melletti ügyfélhatárt, csoporttagság változását, letiltott tagságot, lejárt/rossz típusú hitelesítést, visszavont munkamenetet, valamint az UAC/admin/unattended kombinációkat. Külön negatív próba védi a beépített szerepek módosítását, a másik ügyfélhez írást és a kényszerített RLS kikapcsolását.

A `boundaries` tesztcsomag az összes API-végpontot kiolvassa a forrásból, és mindegyiken kipróbálja: munkamenet nélkül, másik ügyfél adminisztrátoraként, másik oldalról és hamis tokennel küldött kérésként, minden joggal az egyetlen szükséges kivételével, régi passkey-belépéssel, végül kizárólag a szükséges joggal. Ha új végpont kerül a szerverbe, a teszt addig hibás, amíg a jogát meg nem adjuk.

## English

The internal `midas_server::authorization::Authorizer` evaluates a current browser session, tenant, target device and requested operation. Default access is denied. It does not execute remote actions or issue signed grants. Permission changes and remote decisions are [audited](audit.md#english). The administration API and web-panel access management operate as described below; the [unattended server policy](felugyelet-nelkuli-hozzaferes.md#english) describes the new configuration and session-decision layer separately.

### Roles and scope

| Role | Default grants |
| --- | --- |
| Observer | Device and monitoring reads |
| Technician | Observer grants plus normal screen viewing/control |
| Administrator | All catalog permissions within the explicitly assigned tenant and scope |

Administrator never implies cross-tenant membership, bypasses a denial or replaces fresh passkey verification. Built-in roles/permissions are immutable to the runtime database identity; changes require migrations. Custom roles contain allows and denials. Role names are unique case-insensitively, so built-in names cannot be reused. Definitions are global, while assignments are tenant scoped. A tenant's `access.manage` does not automatically authorize changing global definitions; future administration must require distinct platform authority.

Memberships, role assignments and individual overrides use forced tenant RLS. Scope may cover a tenant, site, group or device. Device site/group membership is resolved from actual inventory, never caller assertions. Composite foreign keys preserve tenant ownership of scopes.

Every applicable denial wins over every allow, including narrower device grants and Administrator assignments. A decision without a device covers the whole tenant: it needs a tenant-scope allow and any narrower-scope denial rejects it. `remote.*` permissions always require a concrete device. Disabling a role removes its allows but keeps its denials; remove the assignment to lift them. Missing grants, unknown permissions and wildcards are denied. After the initial session check, decisions read fresh state in a consistent read-only transaction that rechecks the session, batching requested permissions in one query. There is no background policy polling or stale allow cache. Assignment removal, group changes, disabled roles and disabled memberships affect the next decision. Database validation requires forced RLS on every tenant table.

### Tenant context

`tenants` lists the session operator's enabled memberships. A transaction-local operator context can read only its own memberships and those tenants' names; it grants no other tenant data, writes or other operators' memberships. Only a validated session sets it, and pooled connections clear it.

`tenant_context` returns the tenant name and permissions granted at any scope without a tenant-wide denial. It only adapts navigation; every operation keeps its own current authorization check. Non-members, disabled members and unknown tenants receive the same answer.

### Administration

Platform administrator is a separate flag on the global operator identity. Only trusted provisioning (later the first-run setup) sets it; it cannot be obtained self-service. Platform administrators create tenants, becoming an enabled member and tenant-wide Administrator, and technician accounts with one-time initial recovery codes. Only the creation response contains the codes; the database stores digests and the audit records the creation without secrets.

An operator with tenant-wide `access.manage` can list members, add an existing technician by exact login, enable or disable memberships, assign roles and individual allows or denials at tenant, site, group or device scope, and create sites. Every change requires a passkey sign-in within five minutes, a CSRF token and an audit record in the same transaction. Viewing the configuration does not need a fresh passkey.

Managers cannot exceed their own access: granting a role or allow, removing a denial and re-enabling a member with existing grants require holding every affected permission tenant-wide, otherwise the answer is `escalation_denied`. Adding denials and removing grants are always allowed. Non-members, unknown tenants, unknown logins and missing objects all receive `not_found`. Global role definitions remain internal-only.

`…` stands for `/api/tenants/{id}`. The table has every endpoint that asks for a sign-in; the `boundaries` trial goes through all of them.

| Required permission | `GET` | With a fresh passkey | Without a new passkey sign-in |
| --- | --- | --- | --- |
| being signed in | `/api/session`, `/api/sessions`, `/api/tenants`, `/api/roles`, `/api/account/push` | – | `DELETE …/devices/{device}/remote-requests/{request}`, `DELETE /api/sessions/{id}`, `POST /api/account/passkeys/start`, `POST /api/account/passkeys/finish`, `POST /api/session/logout`, `POST /api/account/push`, `POST /api/account/push/{subscription}/test`, `DELETE /api/account/push/{subscription}` |
| membership of the customer | `…`, `…/devices`, `…/emergency-stop` | – | – |
| `access.manage` | `…/members`, `…/sites`, `…/groups`, `…/unattended-policy` | `PUT …/unattended-policy`, `PUT …/devices/{device}/unattended-policy`, `POST …/sites`, `POST …/groups`, `PUT …/groups/{group}/devices/{device}`, `DELETE …/groups/{group}/devices/{device}`, `POST …/members`, `PUT …/members/{operator}`, `POST …/assignments`, `DELETE …/assignments/{assignment}`, `POST …/overrides`, `DELETE …/overrides/{rule}` | – |
| `device.enroll` | `…/devices/pending`, `…/devices/decisions` | `POST …/enrollment-tokens`, `POST …/devices/{device}/approve`, `POST …/devices/{device}/reject`, `POST …/devices/{device}/revoke` | – |
| `remote.view` and `remote.control` | – | `POST …/quick` | – |
| `package.manage` or `updates.manage` | `…/packages` | – | – |
| `updates.manage` | `…/patches`, `…/devices/{device}/patches`, `…/devices/{device}/restarts` | `PUT …/patches/{update}/{revision}/{level}/{scope}`, `DELETE …/patches/{update}/{revision}/{level}/{scope}`, `POST …/devices/{device}/restarts` | `DELETE …/devices/{device}/restarts/{restart}` |
| `policy.manage` | `…/maintenance-windows`, `…/policies`, `…/alert-channels`, `…/alert-recipients` | `PUT …/maintenance-windows/{level}/{scope}`, `DELETE …/maintenance-windows/{level}/{scope}`, `PUT …/policies/{level}/{scope}/{key}`, `DELETE …/policies/{level}/{scope}/{key}`, `PUT …/alert-recipients`, `POST …/alert-channels`, `POST …/alert-channels/{channel}/test`, `DELETE …/alert-channels/{channel}` | – |
| `monitor.read` | `…/alerts`, `…/alerts/open`, `…/devices/{device}/metrics`, `…/devices/{device}/alerts` | – | `POST …/devices/{device}/refresh` |
| `script.execute` | `…/remediations`, `…/devices/{device}/scripts`, `…/devices/{device}/script-runs`, `…/devices/{device}/script-runs/{run}` | `POST …/devices/{device}/script-runs`, `POST …/script-jobs`, `POST …/remediations`, `PUT …/remediations/{rule}` | `DELETE …/devices/{device}/script-runs/{run}`, `DELETE …/script-jobs/{job}`, `DELETE …/remediations/{rule}` |
| `script.manage` or `script.execute` | `…/script-jobs`, `…/scripts`, `…/scripts/{script}`, `…/scripts/{script}/versions/{version}` | – | – |
| `directory.discover` | `…/directory-connector`, `…/directory/computers` | `PUT …/directory-connector` | – |
| `audit.read` | – | – | `POST …/audit/search`, `POST …/audit/verify` |
| `recording.read` | `…/recordings` | `POST …/recordings/{recording}/parts/{part}` | – |
| `recording.manage` | – | `DELETE …/recordings/{recording}` | – |
| `report.read` | – | – | `POST …/reports` |
| `report.manage` | `…/report-schedules` | `POST …/report-schedules`, `DELETE …/report-schedules/{schedule}` | – |
| `access.manage` | `…/directory-groups` | `POST …/directory-groups`, `DELETE …/directory-groups/{mapping}` | – |
| `device.read` | `…/devices/{device}`, `…/devices/{device}/inventory`, `…/devices/{device}/health`, `…/devices/{device}/policy`, `…/devices/{device}/maintenance`, `…/devices/{device}/unattended-policy` | – | – |
| `terminal.execute` | `…/devices/{device}/terminals` | – | `DELETE …/devices/{device}/terminals/{terminal}` |
| `domain.join` | `…/devices/{device}/domain-join` | `POST …/devices/{device}/domain-join/units`, `POST …/devices/{device}/domain-join`, `POST …/devices/{device}/domain-join/start` | `DELETE …/devices/{device}/domain-join/{join}` |
| `device.read` and `remote.view` | – | – | `POST …/devices/{device}/remote-sessions` |
| `device.read` and `remote.view` and `remote.control` | – | – | `POST …/devices/{device}/remote-requests` |
| `remote.view` | `…/devices/{device}/remote-requests/{request}` | – | – |
| `remote.control` | `…/devices/{device}/remote-requests/{request}/ice`, `…/devices/{device}/remote-requests/{request}/chat/{after}` | – | `POST …/devices/{device}/remote-requests/{request}/media`, `POST …/devices/{device}/remote-requests/{request}/chat` |
| `device.read` and `remote.view` and `remote.control` and `remote.unattended` | – | `POST …/devices/{device}/unattended-check`, `POST …/devices/{device}/unattended-requests` | – |
| `package.manage` | – | `POST …/packages`, `POST …/packages/{package}`, `DELETE …/packages/{package}` | `PUT …/packages/{package}/parts/{part}` |
| `alert.acknowledge` | – | – | `POST …/alerts/{alert}/acknowledge` |
| `script.manage` | – | `POST …/scripts`, `POST …/scripts/{script}/versions`, `PUT …/scripts/{script}` | – |
| `emergency.stop` | – | `DELETE …/emergency-stop` | `POST …/emergency-stop` |
| platform administrator | `/api/platform/emergency-stop`, `/api/platform/backup`, `/api/platform/operators`, `/api/platform/providers`, `/api/platform/agent-releases` | `POST /api/platform/providers`, `PUT /api/platform/providers/{provider}/secret`, `DELETE /api/platform/providers/{provider}`, `PUT /api/platform/operators/{operator}`, `POST /api/platform/operators/{operator}/recovery`, `POST /api/platform/agent-releases`, `POST /api/platform/agent-releases/{version}/stage`, `POST /api/admin/tenants`, `POST /api/admin/operators`, `DELETE /api/platform/emergency-stop` | `POST /api/platform/audit/search`, `POST /api/platform/audit/verify`, `PUT /api/platform/agent-releases/{version}/{platform}/parts/{part}`, `POST /api/platform/emergency-stop` |

The web panel's Access view manages members, roles, rules and sites; the platform administrator's Customers view creates tenants and technicians and shows the codes once.

The **Operator accounts** card on the same page decides about somebody else's account, with a fresh passkey and audited:

- **Disabling:** every session, remote support and terminal of the account ends at once, its platform administration is removed, and its scheduled work does not start. Its roles at customers stay without effect until the account is enabled again.
- Giving and removing **platform administration**. Nobody can change their own account, so one administrator always remains.
- **New recovery codes** after a lost passkey; the old codes and sessions become invalid, and the passkeys are deleted on request. An account from a directory gets no codes, because they would get around the directory.

### Permission catalog

| Identifier | Operation | Fresh passkey |
| --- | --- | --- |
| `device.read` | Inventory reads | No |
| `device.enroll` | Agent enrollment: tokens, approval, rejection, revocation | Yes |
| `monitor.read` | Monitoring reads | No |
| `remote.view` | Screen viewing | No |
| `remote.control` | Normal remote input | No |
| `remote.admin` | Administrative support mode | Yes |
| `remote.uac.interact` | Windows UAC in either mode | Yes |
| `remote.unattended` | Unattended server request | Yes |
| `remote.clipboard` | Text clipboard both ways during remote support | No |
| `remote.files.upload` | Sending files to the device during remote support | Yes |
| `remote.files.download` | Downloading files from the device during remote support | Yes |
| `remote.audio` | Listening to the sound of the device during remote support | No |
| `remote.record` | [Recording](felvetel.md#english) remote support, where the customer's rule allows it | No |
| `recording.read` | Watching recordings | Yes |
| `recording.manage` | Deleting recordings | Yes |
| `report.read` | Making a [report](riportok.md#english) | No |
| `report.manage` | Sending reports regularly | Yes |
| `terminal.execute` | Background terminal | Yes |
| `files.read` | Background file reads | No |
| `files.write` | Background file changes | Yes |
| `system.manage` | Managing [processes and services](hattereszkozok.md#english) | Yes |
| `script.execute` | Script execution | Yes |
| `script.manage` | Writing and archiving scripts in the library | Yes |
| `package.manage` | Uploading and archiving [installer packages](csomagok.md#english) | Yes |
| `updates.manage` | Update management | Yes |
| `domain.join` | Domain joining | Yes |
| `directory.discover` | Directory connector designation and discovery | Yes |
| `access.manage` | Tenant access administration | Yes |
| `policy.manage` | Customer, site and group policy administration | Yes |
| `alert.acknowledge` | Alert acknowledgement | No |
| `audit.read` | Tenant audit reads | No |
| `emergency.stop` | [Emergency stop](veszleallitas.md#english) of the whole customer | Only for lifting |

Fresh currently means a verified passkey login within five minutes, with a still-valid session and credential version. Password+TOTP and recovery never qualify, including for Administrators. Future request-bound step-up verification and short-lived execution grants remain separate work.

### Remote eligibility

`check_remote_request` requires a concrete device and checks `device.read`, `remote.view` and `remote.control`; administrative mode additionally requires `remote.admin`. UAC separately requires `remote.uac.interact` in either mode and a Windows target. Unattended requests require `remote.unattended`, a server target and both tenant/device `unattended_enabled` flags; both default to false. The `transfer` part of an attended or unattended request can separately ask for the clipboard (`remote.clipboard`), sending files (`remote.files.upload`), downloading files (`remote.files.download`), the sound of the device (`remote.audio`) and, in an attended request, recording (`remote.record`); none is on by default. Requested parts go into the signed grant and the local consent window, and every renewal and the picture start check the same permissions again (MIDAS-055). The built-in Technician role gets none of them; Administrator gets all of them.

The same device and policy conditions apply when `authorize` is called with `remote.uac.interact` or `remote.unattended` alone. The result is only a policy decision. It does not prove absence of a local user or replace authenticated OS-session targeting, consent, reason, expiry, audit or an agent-validated grant. It cannot by itself start capture, input, UAC interaction or commands. Normal-mode UAC permission does not elevate the local user's Windows account.

### Provisioning and verification

`set_membership`, `create_role`, `assign_role`, `override_permission`, `remove_assignment` and `remove_override` are trusted internal provisioning calls. They do not authorize their caller. Callers supply the actor; each change and its audit record share one transaction. Public integration requires administrative permission, fresh authentication and CSRF. Removing a denial can increase access. There is no automatically provisioned administrator or cross-tenant bypass.

`just test-database` uses real PostgreSQL and software-generated WebAuthn signatures to verify roles/overrides, denial precedence, tenant/site/group/device scope, identical device IDs across tenants, changing group membership, disabled memberships, expired/wrong-method authentication, revoked sessions and normal/admin/UAC/unattended cases. Negative tests also cover built-in role mutation, cross-tenant writes and missing forced RLS.

The `boundaries` trial reads every API endpoint from the source and tries each one: without a session, as another customer's administrator, as a request from another page and with a forged token, with every permission but the one it needs, with an old passkey sign-in, and finally with exactly the needed permission. When a new endpoint is added to the server, the trial fails until its permission is stated.
