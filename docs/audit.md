# Audit / Audit

[English](#english)

## Magyar

A `midas_server::audit` csak hozzáfűzhető alapauditot ad. Két külön lánc van: az ügyfélhez kötött `tenant_audit` és a `platform_audit`. Az utóbbi a globális technikusidentitás eseményeit és az ügyfélhez nem köthető eseményeket tárolja, például a belépést vagy egy nem létező ügyfélre szóló kérést. A láncokat [külső ellenőrzőpontok](#külső-ellenőrzőpontok) védik. A naplónak nincs lejárata; hogy miért, és mi lesz vele az ügyfél távozásakor, az [adatkezelés](adatkezeles.md) írja le.

### Rögzített események

| Művelet | Lánc | Tartalom |
| --- | --- | --- |
| `auth.sign_in` | platform | Sikeres belépés munkamenettel, illetve hibás hitelesítő adat; mód és forráscím. A technikus csak létező fióknál szerepel. |
| `auth.sign_out`, `session.revoke` | platform | Kijelentkezés és saját munkamenet visszavonása |
| `access.role_create` | platform | Globális szerepdefiníció neve és szabályai |
| `access.membership_set` | ügyfél | Ügyféltagság engedélyezése vagy letiltása |
| `access.role_assign`, `access.role_unassign` | ügyfél | Szerephozzárendelés és hatóköre |
| `access.override_set`, `access.override_remove` | ügyfél | Egyedi engedély vagy tiltás és hatóköre |
| `remote.request` | ügyfél vagy platform | Távvezérlési kérés jogosultsági döntése: mód, UAC, unattended, cél és eredmény |

Minden bejegyzés tartalmazza a végrehajtót, ha van: technikus és munkamenet. A megbízható belső beállítás `Actor::SYSTEM` jelöléssel kerül be. A jogosultságváltozás és az auditbejegyzés ugyanabban a tranzakcióban jön létre; sikertelen auditírásnál a változás sem marad meg. Engedélyező távvezérlési döntést vagy új belépési munkamenetet a szerver nem ad vissza, ha az audit nem íródott be; a munkamenetet ilyenkor visszavonja.

A hibás formátumú és a próbálkozáskorlát miatt elutasított kéréseket nem rögzítjük egyenként, így a napló nem nőhet korlátlanul. Az egyszerű olvasási jogosultság-ellenőrzések sem kerülnek auditba. A passkey-belépés hibájánál a technikus azonosítója nem ismert, ezért csak a mód és a forrás szerepel.

### Titkok kizárása

Az eseményeket a szerver csak típusos belső értékekből állítja össze, mérethatárral. Nem kerül auditba jelszó, TOTP-kód, helyreállító kód, munkamenet-azonosító süti, CSRF-érték, passkey-válasz vagy nem létező fióknál a beküldött belépési név. A munkamenet nyilvános UUID-je nem hitelesítő adat.

### Hozzáfűzés és integritás

A futtatófiók csak olvashat és meghatározott oszlopokba szúrhat be. Módosítást, törlést és csonkolást a jogosultságok és adatbázis-triggerek is tiltanak. Az adatbázis-kapcsolat ellenőrzése elutasítja azt a futtatófiókot, amely módosíthatná vagy törölhetné az auditot, illetve ha az ügyfélaudit RLS-e nincs kényszerítve.

Az adatbázis-trigger láncon belüli tranzakciós zár alatt adja a sorszámot, az időbélyeget, az előző hash-t és a SHA-256 hash-t. A hívó ezeket nem adhatja meg. A `verify_tenant` és `verify_platform` újraszámolja a láncot, jelzi az első hibás bejegyzést, és visszaadja a lánc hosszát és utolsó hash-ét. Így kimutatható a közbenső átírás és törlés. A lánc végének levágását és egy adatbázis-rendszergazda által újraszámolt láncot önmagából nem lehet kimutatni: a maradék hibátlannak látszik. Erre valók a külső ellenőrzőpontok.

### Külső ellenőrzőpontok

Az ellenőrzőpont aláírt kijelentés arról, hogy egy adott pillanatban melyik lánc milyen hosszú volt, és mi volt az utolsó bejegyzés hash-e. Tartalma: sorszám, időpont, a szerver címe, az előző ellenőrzőpont hash-e, és lánconként az ügyfél azonosítója, a hossz és a hash. Név, esemény vagy más adat nincs benne. Óránként készül, ha bármelyik lánc változott, változás nélkül naponta egyszer. Az aláírókulcs (Ed25519) a szerver `secrets/audit.key` fájlja.

Bizonyítékká attól válik, hogy **olyan helyre kerül, amelyhez a szerver és az adatbázis rendszergazdája nem fér hozzá**. Három hely adható meg a `setup.toml` fájlban, akár egyszerre is; utána futtasd újra a `midas-setup install` parancsot.

```toml
[audit]
folder = "/mnt/audit"                      # csak hozzáfűzhető, máshol őrzött megosztás
url = "https://archive.example.com/midas"  # HTTPS-fogadó; POST, 2xx válasz jelenti az átvételt
token_file = "/root/audit-token"           # a fogadó Bearer tokenje
mail = "auditor@example.com"               # postafiók, amelyet az ellenőr kezel
every_minutes = 60                         # 5 és 1440 között
```

- **Mappa:** minden ellenőrzőpont külön fájl, amelyet a szerver egyszer hoz létre, és soha nem ír felül. A mappa jogait a másik oldalon kell beállítani: a szerver létrehozhat fájlt, de ne törölhessen és ne módosíthasson. Ugyanazon a gépen lévő helyi mappa nem bizonyíték.
- **HTTPS-fogadó:** például naplóarchívum vagy egyszer írható tárhely. Saját tanúsítvány gyökere a `ca` beállításban adható meg.
- **E-mail:** a `[mail]` levelezőjén, mellékletként.

Sikertelen kézbesítést a szerver egyre ritkábban, de korlátlan ideig ismétel, sorrendben. A lemaradást a `midas-setup check` és a panel Audit oldala is mutatja. Külső hely nélkül is készül ellenőrzőpont, de csak a szerveren marad, és ezt mindkét hely jelzi.

### Ellenőrzés a külső példányokkal

Telepítéskor jegyezd fel a nyilvános kulcsot a szerveren kívül:

```bash
sudo midas-setup audit key
```

Ellenőrzéskor hozd vissza a kívül őrzött fájlokat egy mappába, és add meg a feljegyzett kulcsot:

```bash
sudo midas-setup audit verify --checkpoints /media/evidence --key <feljegyzett kulcs>
```

| Jelzés | Jelentés |
| --- | --- |
| `REWRITTEN` | a megadott sorszámok között átírtak vagy kicseréltek egy bejegyzést |
| `CUT SHORT` | a napló vége hiányzik |
| `REMOVED` | egy ügyfél teljes naplója hiányzik |
| `BROKEN` | a lánc önmagának is ellentmond |
| `REJECTED` | a fájlt nem ezzel a kulccsal írták alá, vagy megváltoztatták |
| `CONFLICT` | két ellenőrzőpont ellentmond egymásnak: ugyanaz a kulcs két történetet írt alá |
| `NOT KEPT` | egy sorszám hiányzik a kívül őrzött példányok közül |
| `SET BACK` | a szervert egy korábbi mentésből állították vissza |
| `LOST` | a visszaállítással elveszett bejegyzések egy láncban |
| `DELETED` | egy távozó ügyfelet a naplójával együtt töröltek, a platformnapló szerint is |

A parancs eltérésnél 1-es kóddal lép ki. Kiírja azt is, hány bejegyzés újabb az utolsó ellenőrzőpontnál; ezekre még nincs külső bizonyíték. Ha a kulcs a szerverrel együtt illetéktelen kézbe kerül, a támadó hamis új ellenőrzőpontokat készíthet, de a már kívül őrzötteket nem változtathatja meg.

#### Visszaállított szerver

A [visszaállítás](mentes.md) valóban visszaveti a naplót a mentés idejére. A visszaállított szerver ezt az első ellenőrzőpontjában maga is aláírja, és a sorszámozást a korábbi példányok után folytatja. Az ellenőrzés kiírja a visszaállítás idejét és az elveszett bejegyzéseket, majd eltérést jelez, mert visszaállítással nyomot is el lehet tüntetni. Ha a visszaállítás indokolt volt, a sorszámával elfogadható:

```bash
sudo midas-setup audit verify --checkpoints /media/evidence --key <feljegyzett kulcs> --restored <sorszám>
```

### Keresés

A panel **Audit** oldala az ügyfél naplóját mutatja annak, akinek teljes körű `audit.read` joga van; a **Platformnapló** a platformadminisztrátoroké. Mindkettőn van szűrés, és az **Ellenőrzés** gomb újraszámolja a láncot, majd összeveti a legutóbbi ellenőrzőponttal. Végpontok: `POST /api/tenants/{id}/audit/search` és `/audit/verify`, illetve ugyanez `/api/platform` alatt. A szűrés a kérés törzsében utazik, hogy ne kerüljön címekbe.

A `search_tenant` és a `verify_tenant` az adott ügyfélre teljes körű `audit.read` jogot és érvényes munkamenetet kér. Szűrhető műveletre, eredményre, végrehajtóra, érintett technikusra, gépre, időszakra, és sorszám szerint lapozható; legfeljebb 500 találatot ad. A platformaudit keresése platformadminisztrátori jogot kér.

### Ellenőrzés

A `just test-database` valódi PostgreSQL-en ellenőrzi a belépések, kijelentkezés, jogosultságváltozások és távvezérlési döntések kereshetőségét, a titkok hiányát, az RLS-t, a tiltott módosítást, törlést és csonkolást, a párhuzamos hozzáfűzést, a hibás auditírás miatti elutasítást, valamint az átírás és törlés kimutatását. Az ellenőrzőpontok próbája adatbázis-rendszergazdaként ír át egy bejegyzést a lánc teljes újraszámolásával, levágja egy másik végét, töröl egy harmadikat, és egy negyediket a levágás után újranöveszt. Az adatbázisban mind a négy hibátlannak látszik; a külső példányok mindegyiket kimutatják.

A titkok kizárását a próba végén gépi ellenőrzés igazolja a teljes tesztcsomag összes naplóbejegyzésén: egyetlen mező neve sem utalhat jelszóra, tokenre vagy kódra, és egyetlen érték sem hasonlíthat kulcsra vagy tokenre.

## English

`midas_server::audit` provides an append-only baseline audit with two chains: tenant-bound `tenant_audit` and `platform_audit`. The platform chain stores global operator identity events and events that cannot be attributed to a tenant, such as sign-ins or a request for a non-existent tenant. [External checkpoints](#external-checkpoints) protect the chains. The log has no expiry; [data handling](adatkezeles.md#english) says why and what happens when a customer leaves.

### Recorded events

| Action | Chain | Content |
| --- | --- | --- |
| `auth.sign_in` | platform | Successful sign-in with session, or invalid credentials; method and source. The operator is recorded only for an existing account. |
| `auth.sign_out`, `session.revoke` | platform | Sign-out and revocation of an own session |
| `access.role_create` | platform | Global role definition name and rules |
| `access.membership_set` | tenant | Tenant membership enabled or disabled |
| `access.role_assign`, `access.role_unassign` | tenant | Role assignment and its scope |
| `access.override_set`, `access.override_remove` | tenant | Individual allow or deny and its scope |
| `remote.request` | tenant or platform | Remote request eligibility decision: mode, UAC, unattended, target and result |

Each record includes the acting operator and session where applicable. Trusted internal provisioning records `Actor::SYSTEM`. Permission changes and their audit records share one transaction, so a failed audit write rolls back the change. The server never returns an allowing remote decision or a new sign-in session whose audit write failed; such a session is revoked.

Malformed and rate-limited requests are not recorded individually so audit growth stays bounded. Plain read authorization checks are not audited. A failed passkey sign-in does not reveal the operator, so only method and source are recorded.

### Excluding secrets

Events are built only from typed internal values with a size limit. Passwords, TOTP codes, recovery codes, session cookies, CSRF values, passkey responses and submitted login names of non-existent accounts are never stored. The public session UUID is not a credential.

### Append-only storage and integrity

The runtime role can only read and insert specific columns. Grants and database triggers block updates, deletes and truncation. Database connection validation rejects a runtime role that could update or delete audit records, or a tenant audit without forced RLS.

A database trigger assigns sequence, timestamp, previous hash and SHA-256 hash under a per-chain transaction lock; callers cannot supply them. `verify_tenant` and `verify_platform` recompute the chain, report the first invalid record and return chain length and head hash. This detects rewriting and deletion inside the chain. Cutting off the tail, or a chain recomputed by a database administrator, cannot be shown from the chain itself: what is left looks intact. That is what the external checkpoints are for.

### External checkpoints

A checkpoint is a signed statement of how long each chain was at a given moment and what the hash of its last entry was. It holds a number, the time, the server's address, the hash of the previous checkpoint, and for each chain the customer's identifier, the length and the hash. There is no name, event or other data in it. One is made every hour when any chain has changed, and once a day without a change. The signing key (Ed25519) is the server's `secrets/audit.key` file.

It becomes evidence by being **kept where the administrator of the server and the database cannot reach it**. Three places can be given in `setup.toml`, also at the same time; run `midas-setup install` again afterwards.

```toml
[audit]
folder = "/mnt/audit"                      # an append-only share kept elsewhere
url = "https://archive.example.com/midas"  # HTTPS receiver; POST, a 2xx answer means it was taken
token_file = "/root/audit-token"           # the receiver's bearer token
mail = "auditor@example.com"               # a mailbox the auditor looks after
every_minutes = 60                         # between 5 and 1440
```

- **Folder:** every checkpoint is a file of its own, which the server creates once and never overwrites. The rights have to be set on the other side: the server may create files, but must not be able to delete or change them. A local folder on the same machine is not evidence.
- **HTTPS receiver:** for example a log archive or write-once storage. The root of its own certificate can be given in `ca`.
- **E-mail:** through the mail server in `[mail]`, as an attachment.

The server repeats a failed delivery less and less often but without a limit, in order. `midas-setup check` and the panel's Audit page show when a place is behind. Without an outside place checkpoints are still made, but stay on the server only, and both of them say so.

### Verification with the outside copies

Note the public key somewhere outside the server when you set it up:

```bash
sudo midas-setup audit key
```

To verify, bring the files kept outside back into a folder and give the key you noted:

```bash
sudo midas-setup audit verify --checkpoints /media/evidence --key <the key you noted>
```

| Word | Meaning |
| --- | --- |
| `REWRITTEN` | an entry between the given numbers was rewritten or replaced |
| `CUT SHORT` | the end of the log is missing |
| `REMOVED` | a customer's whole log is missing |
| `BROKEN` | the chain contradicts itself |
| `REJECTED` | the file was not signed with this key, or was changed |
| `CONFLICT` | two checkpoints contradict each other: the same key signed two stories |
| `NOT KEPT` | a number is missing among the copies kept outside |
| `SET BACK` | the server was restored from an earlier backup |
| `LOST` | entries of a chain that were lost by the restoration |
| `DELETED` | a leaving customer was deleted together with its log, as the platform log says too |

The command exits with code 1 when something does not agree. It also prints how many entries are newer than the last checkpoint; nothing outside covers those yet. If the key falls into the wrong hands together with the server, an attacker can make false new checkpoints but cannot change the ones already kept outside.

#### A restored server

A [restoration](mentes.md#english) really does set the log back to the time of the backup. The restored server signs this itself in its first checkpoint and goes on numbering after the earlier copies. Verification prints the time of the restoration and the entries that are lost, then reports a difference, because a restoration can also be used to remove traces. If it was justified, accept it by its number with `--restored <number>`, as shown above.

### Search

The panel's **Audit** page shows a customer's log to whoever has `audit.read` for the whole customer; the **Platform log** is for platform administrators. Both can be filtered, and the **Verify** button recomputes the chain and compares it with the latest checkpoint. Endpoints: `POST /api/tenants/{id}/audit/search` and `/audit/verify`, and the same under `/api/platform`. The filter travels in the request body so that it does not end up in addresses.

`search_tenant` and `verify_tenant` require a valid session and tenant-wide `audit.read`. Filters cover action, outcome, actor, subject operator, device and time range, with sequence-based paging and at most 500 results. Searching the platform audit needs the right of a platform administrator.

### Verification

`just test-database` uses real PostgreSQL to verify searchable sign-ins, sign-outs, permission changes and remote decisions, absence of secrets, RLS, refused update/delete/truncate, concurrent appends, refusal when the audit write fails, and detection of rewriting and deletion. The trial of the checkpoints acts as a database administrator: it rewrites an entry and recomputes the whole chain, cuts the end off a second one, deletes a third and grows a fourth again after cutting it. All four look intact in the database; the outside copies show every one of them.

At the end of the suite a scan of every audit entry the tests left behind confirms that secrets stay out: no field may be named like a password, token or code, and no value may look like a key or token.
