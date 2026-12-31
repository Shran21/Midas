# Fenyegetésmodell és biztonsági felülvizsgálat / Threat model and security review

[English](#english)

## Magyar

2026. december 30. · MIDAS-083 · SEC-01–SEC-06

Ez a lap leírja, mit véd a MIDAS, kitől, mivel, és mi az, amit nem tud kivédeni. A második fele a független vizsgálónak szól. **A külső vizsgálat még nem történt meg**; a pilot előtt kötelező.

### Mit védünk?

| Érték | Miért fontos? |
| --- | --- |
| Az ügyfelek gépei feletti hatalom | A szerver rendszerjoggal futtathat szkriptet, telepíthet és távvezérelhet. Aki ezt megszerzi, minden kezelt gépet megszerez. |
| Az ügyfelek elválasztása | Egyik ügyfél kezelője nem láthat és nem tehet semmit a másiknál. |
| Kulcsok | agent-tanúsítványok kiállítója, audit-aláíró, mentés helyreállító kulcsa, kiadói kulcs, kódaláíró tanúsítvány |
| A napló hitelessége | Csak akkor bizonyít, ha észrevétlenül nem írható át. |
| Személyes adatok | [Adatkezelés](adatkezeles.md): nevek, gépnevek, szkriptek kimenete, távsegítés képe |

### Ki támadhat?

| Támadó | Mire képes? |
| --- | --- |
| Idegen az interneten | eléri a panelt, a beiratkozást és a relét |
| Hálózati megfigyelő | lát, eltérít, visszajátszik csomagokat |
| Kezelt gép felhasználója | programot futtat rendszergazdai jog nélkül, látja a helyi felületet |
| Feltört kezelt gép | bármit küldhet az agent nevében |
| Rosszindulatú vagy megtévesztett kezelő | érvényes fiókkal és passkey-jel dolgozik, a jogai között |
| Egyik ügyfél rendszergazdája | saját ügyfelén belül minden joga megvan |
| Az ellátási lánc | függőség, build vagy letöltés megváltoztatása |
| Aki a szervert megszerezte | mindent olvas és ír, amit a szerver |

### Bizalmi határok és védelmük

| Határ | Fenyegetés | Védelem | Próba |
| --- | --- | --- | --- |
| Internet → panel | jelszótalálgatás, munkamenet-lopás, idegen oldalról küldött kérés, sok nyitott kapcsolat | passkey, munkamenetsüti csak a szerveren feloldható értékkel, Origin- és CSRF-ellenőrzés, szigorú CSP, próbálkozási és kapcsolatkorlát hálózatonként | `authentication`, `sessions`, `boundaries` |
| [Címtár](cimtaras-belepes.md) → panel | hamis vagy cserélt válasz, továbbadott cím, idegen ügyfél csoportja | kibocsátó és alany együtt, aláírás- és `nonce`-ellenőrzés, böngészőhöz kötött egyszeri válasz PKCE-vel, a szerep csak a címtár saját ügyfelénél él | `oidc`, egységtesztek |
| Internet → beiratkozás | idegen gép beiratkozása | egyszer használható vagy korlátozott token, kulcsbirtoklás igazolása, kezelői jóváhagyás | `enrollment` |
| Internet → [gyorssegítség](gyorssegitseg.md) | kód kitalálása, elárasztás kérésekkel, ott maradó hozzáférés | a kód csak bejelentkezett, jogosult kezelőnek jó, egyszer, tíz percig; korlát kezelőnként, hálózatonként és összesen; helyi jóváhagyás, automatikus visszavonás | `quick`, `quick-trial` |
| Agent → szerver | hamis agent, túl nagy vagy hibás üzenet, idegen ügyfél adata | mTLS, visszavonható tanúsítvány, méretkorlát, sorszintű elválasztás az adatbázisban | `enrollment`, protokolltesztek |
| Szerver → agent | hamis vagy visszajátszott parancs | rövid életű, gépre és műveletre szóló, egyszer használható aláírt felhatalmazás; a gép rendszergazdája funkciónként kapcsolja be | `remote_grants`, `script_runs` |
| Kezelő → művelet | jogosulatlan vagy túl széles művelet | művelet- és hatókörszintű jog, friss passkey a kiemelt műveleteknél, audit, vészleállítás | `boundaries`, `authorization` |
| Ügyfél ↔ ügyfél | átlátás, átírás | alkalmazásszintű ellenőrzés és PostgreSQL RLS együtt | `tenants`, `boundaries` |
| Felhasználó → helyi szolgáltatás | jogemelés mappán, csövön, socketen vagy telepítőn át | csak rendszergazdai tulajdonú mappa, név szerint engedélyezett csövek, root segéd külön kapcsolóval | `private-folder`, `remote_ipc` |
| Távsegítés | jóváhagyás nélküli nézés, be nem fejezett munkamenet | helyi jóváhagyás, állandó jelzés, azonnali Befejezés, 30 másodperces felhatalmazás | `remote`, `remote_transport` |
| [Felvétel](felvetel.md) | jelszó a képen, jogosulatlan megtekintés, idegen vagy cserélt felvétel | kizárás a forrásnál, a várakozó képpel együtt; külön jog és friss passkey, auditált megtekintés; csak a szerver által engedélyezett munkamenet; darabonként titkosítva | `recordings`, egységtesztek |
| Szerver → [értesítés](ertesitesek.md) | kérés küldetése belső címre, adat a zárolt képernyőn, értesítés elveszített jog után | csak a böngészők szolgáltatásainak címe adható meg; végig titkosított; alapból gépnév nélkül; jogellenőrzés küldéskor | `push` |
| Szerver → [riport](riportok.md) | más ügyfél adata, képletként lefutó gépnév, rossz címzett | a lekérdezés és az adatbázis is az ügyfélre szűr; semlegesített mezők; a küldéshez külön jog és friss passkey, auditálva | `reports` |
| Relé | belső hálózat elérése a relén át | tiltott címtartományok, rövid életű belépő, végig titkosított tartalom | `check-turn` |
| Kiadás → agent | hamis vagy régebbi agent | kiadói Ed25519-aláírás, Windows-aláírás, verzióhatár, visszatérés hibánál | `agent_updates`, telepítési próbák |
| Függőségek, build | megváltoztatott csomag | rögzített verziók, heti ellenőrzés, alkatrészjegyzék, buildigazolás | Security és Release munkafolyamat |
| Mentés | ellopott vagy kicserélt mentés | csak a helyreállító kulccsal olvasható, a szerver aláírja | `restored`, telepítési próbák |
| Napló | átírás, levágás, eltüntetés | hash-lánc, csak hozzáfűző jog, külső aláírt ellenőrzőpont | `checkpoints` |

### Amit a MIDAS nem tud kivédeni

- **Megszerzett szerver.** A szerver a bizalom gyökere: aki teljesen a kezébe veszi, az agenteken bekapcsolt funkciókat használhatja, és a távsegítés jelzését is átirányíthatja. Csökkenti a kárt, hogy a szkript, a terminál, a fájlkezelő és a távsegítés gépenként, helyben kapcsolható be, a kiadói kulcs nincs a szerveren, és a külső ellenőrzőpont megmutatja a napló átírását.
- **Megszerzett kezelt gép.** Aki rendszergazda a gépen, az agentet is irányítja. Más gépet vagy ügyfelet ezzel nem ér el.
- **Jogait használó rosszindulatú kezelő.** Amit szabad neki, azt megteheti. Az audit rögzíti, a jogai szűkíthetők, a fiókja azonnal letiltható.
- **Megtévesztett felhasználó,** aki jóváhagyja egy idegen kérését. Az ablak megnevezi a technikust és az ügyfelet; a telefonos ellenőrzés szervezési feladat.
- **Elárasztás.** A kapcsolatok és a próbálkozások korlátozottak, de a sávszélesség kimerítése ellen a szolgáltató vagy előtét kell.

### Belső átnézés, 2026. december 30.

A fejlesztő a fenti határokat támadói szemmel átnézte. Ez nem helyettesíti a független vizsgálatot.

| Súly | Találat | Javítás |
| --- | --- | --- |
| Magas | Windowson egy sima felhasználó az agent telepítése előtt létrehozhatta a `ProgramData\MIDAS\agent` mappát. A tulajdonosa maradt, átírhatta a beállítást, és rendszerjogú futtatáshoz juthatott. | Az agent csak a rendszer vagy a rendszergazdák tulajdonában lévő mappát fogad el, az idegent bontatlanul félreteszi, és minden induláskor ellenőrzi. A szerver telepítője megtagadja az idegen mappát. |
| Közepes | Aki ismert egy felhasználónevet, a próbálkozási korlát kimerítésével kizárhatta a kezelőt minden belépésből, passkey-jel is. | Passkeynél és helyreállító kódnál csak a forrás hálózata számít; fiókonként csak a kitalálható jelszó korlátozott. |
| Közepes | IPv6-on a forráskorlát egyetlen címre szólt, így egy ügyfélhálózatból korlátlan próbálkozás indulhatott. | A korlát a /64-es hálózatra szól. |
| Közepes | Félbehagyott kérésekkel tetszőleges számú kapcsolat maradhatott nyitva a panel címén. | Időkorlát a fejlécre, a törzsre és a tétlen kapcsolatra; hálózatonként legfeljebb 256 kapcsolat. |
| Közepes | Kilépő kezelő fiókját nem lehetett letiltani, a platformadmin-jogot elvenni, elveszett passkey után új kódot adni. | Kezelői fiókok kártya a platform oldalán, friss passkey-jel és auditálva. |
| Közepes | A címtáras belépés próbálkozási korlátja magasabb volt a címtárak szokásos zárolási határánál, így kívülről zárolni lehetett az ügyfél AD-fiókjait. | Tíz perc alatt öt próbálkozás fiókonként. |
| Alacsony | A passkey-belépés elárulta, létezik-e egy felhasználónév. | Ismeretlen névre is hihető válasz jön. |
| Alacsony | A Linux-agent frissítő segédje akkor is elfogadta a beállítást, ha a rooton kívül más is írhatta volna, és csere közben követhetett volna egy linket. | Csak a root által írható beállítás számít; linket és csövet nem nyit meg. |
| Alacsony | Az agent verziószövegével sortörés kerülhetett a szervernaplóba. | Csak látható ASCII-karakter fogadható el. |

### A független vizsgálónak

**Terjedelem:** a szerver és a panel, a Windows- és a Linux-agent, a beiratkozás, a távsegítés jelzése és reléje, a telepítők, a frissítés és a mentés. Nem része a felhasznált külső szoftver (PostgreSQL, eturnal), csak a beállításuk.

**Környezet:** a pilot éles rendszerétől elkülönített szerver, amelyet a [Linux](telepites-linux.md)- vagy a [Windows](telepites-windows.md)-leírás szerint telepítünk; két ügyfél, ügyfelenként egy Windows- és egy Linux-gép, kitalált adatokkal; minden szerepkörhöz egy fiók. A forrás és az összes próba nyilvános. A vizsgálat kezdete előtt írásos megbízás kell a terjedelemmel, az időszakkal és a kapcsolattartóval.

**Javasolt kérdések**

1. Elér-e bármit egy ügyfél adminisztrátora a másik ügyfélnél?
2. Szerez-e rendszerjogot a kezelt gép egyszerű felhasználója az agent, a tálcaprogram, a jóváhagyó ablak vagy a telepítő segítségével?
3. Futtat-e bármit egy gépen, aki az agent tanúsítványát vagy a hálózatot birtokolja, de a szervert nem?
4. Megkerülhető-e a friss passkey, a helyi jóváhagyás vagy a Befejezés?
5. Eltüntethető-e egy művelet nyoma úgy, hogy a külső ellenőrzőpont ne mutassa?
6. Telepíthető-e hamis agentkiadás vagy visszaállítható-e cserélt mentés?

**Jegyzőkönyv:** vizsgáló, időszak, commit, környezet, módszer; találatonként leírás, reprodukció, hatás, súly (CVSS 4.0), javaslat. A találatok privát bejelentésben ([SECURITY.md](../SECURITY.md)) érkezzenek.

**Lezárás:** a kritikus és magas találat javítását ugyanaz a vizsgáló próbálja újra. A közepes és alacsony találathoz javítás vagy írásos kockázatvállalás kell. A pilot (MIDAS-086) csak ezután indulhat.

## English

December 30, 2026 · MIDAS-083 · SEC-01–SEC-06

This page describes what MIDAS protects, from whom, with what, and what it cannot prevent. Its second half is for the independent reviewer. **The external review has not taken place yet**; it is mandatory before the pilot.

### What do we protect?

| Asset | Why does it matter? |
| --- | --- |
| Power over the customers' devices | The server can run scripts, install and control remotely with the rights of the system. Whoever gets it gets every managed device. |
| Separation of customers | An operator of one customer can neither see nor do anything at another. |
| Keys | issuer of agent certificates, audit signer, recovery key of the backups, publisher key, code-signing certificate |
| Integrity of the log | It proves something only if it cannot be rewritten unnoticed. |
| Personal data | [Data handling](adatkezeles.md#english): names, device names, output of scripts, picture of remote support |

### Who may attack?

| Attacker | What can they do? |
| --- | --- |
| Stranger on the Internet | reaches the panel, the enrolment and the relay |
| Network observer | sees, diverts and replays packets |
| User of a managed device | runs programs without administrator rights, sees the local interface |
| Compromised managed device | can send anything in the agent's name |
| Malicious or deceived operator | works with a valid account and passkey, within their rights |
| Administrator of one customer | has every right within their own customer |
| Supply chain | changes a dependency, the build or a download |
| Whoever took over the server | reads and writes everything the server can |

### Trust boundaries and their protection

| Boundary | Threat | Protection | Trial |
| --- | --- | --- | --- |
| Internet → panel | guessed passwords, stolen sessions, requests from other pages, many open connections | passkeys, session cookie with a value only the server can resolve, Origin and CSRF checks, strict CSP, limits on attempts and connections per network | `authentication`, `sessions`, `boundaries` |
| [Directory](cimtaras-belepes.md#english) → panel | forged or exchanged answers, addresses given on, groups of another customer | issuer and subject together, signature and `nonce` checks, a one-time answer bound to the browser with PKCE, roles only at the directory's own customer | `oidc`, unit tests |
| Internet → enrolment | enrolling a foreign device | single-use or limited token, proof of key possession, approval by an operator | `enrollment` |
| Internet → [quick support](gyorssegitseg.md#english) | guessing a code, flooding with requests, access that stays | a code works only for a signed-in operator with the rights, once, for ten minutes; limits per operator, per network and altogether; local consent, revoked by itself | `quick`, `quick-trial` |
| Agent → server | false agent, oversized or broken message, another customer's data | mTLS, revocable certificate, size limits, row-level separation in the database | `enrollment`, protocol tests |
| Server → agent | false or replayed command | short-lived signed grant for one device and operation, usable once; the device's administrator turns functions on one by one | `remote_grants`, `script_runs` |
| Operator → operation | unauthorised or too broad operation | rights by operation and scope, fresh passkey for privileged ones, audit, emergency stop | `boundaries`, `authorization` |
| Customer ↔ customer | seeing, changing | checks in the application together with PostgreSQL RLS | `tenants`, `boundaries` |
| User → local service | elevation through a folder, pipe, socket or installer | only folders owned by administrators, pipes for named parties, root helper with a switch of its own | `private-folder`, `remote_ipc` |
| Remote support | watching without consent, a session that does not end | local consent, permanent indicator, immediate End, 30-second grant | `remote`, `remote_transport` |
| [Recording](felvetel.md#english) | a password in the picture, unauthorised viewing, foreign or exchanged recordings | left out at the source, together with waiting pictures; a right of its own and a fresh passkey, audited viewing; only sessions the server allowed; encrypted piece by piece | `recordings`, unit tests |
| Server → [notification](ertesitesek.md#english) | making the server call an internal address, data on a locked screen, notifications after a right was lost | only addresses of the browsers' services are taken; encrypted all the way; no device name by default; rights checked when sending | `push` |
| Server → [report](riportok.md#english) | data of another customer, a device name run as a formula, a wrong recipient | both the query and the database keep to the customer; neutralised fields; sending needs a right of its own and a fresh passkey, audited | `reports` |
| Relay | reaching the internal network through the relay | forbidden address ranges, short-lived credentials, content encrypted all the way | `check-turn` |
| Release → agent | false or older agent | publisher's Ed25519 signature, Windows signature, version limit, return after a failure | `agent_updates`, installation trials |
| Dependencies, build | changed package | pinned versions, weekly check, bill of materials, build attestation | Security and Release workflows |
| Backup | stolen or exchanged backup | readable only with the recovery key, signed by the server | `restored`, installation trials |
| Log | rewriting, cutting, removing | hash chain, append-only right, signed checkpoints kept outside | `checkpoints` |

### What MIDAS cannot prevent

- **A server taken over.** The server is the root of trust: whoever controls it fully can use the functions turned on at the agents and can also divert the signalling of remote support. The damage is limited because scripts, the terminal, the file manager and remote support are turned on locally on each device, the publisher key is not on the server, and the outside checkpoint shows a rewritten log.
- **A managed device taken over.** An administrator of the device controls its agent as well. That does not reach another device or customer.
- **A malicious operator within their rights.** What they may do, they can do. The audit records it, their rights can be narrowed, and their account can be disabled at once.
- **A deceived user** who approves a stranger's request. The window names the technician and the customer; checking by phone is up to the organisation.
- **Flooding.** Connections and attempts are limited, but exhausted bandwidth needs the provider or a service in front.

### Internal review, December 30, 2026

The developer went through the boundaries above as an attacker would. This does not replace the independent review.

| Severity | Finding | Fix |
| --- | --- | --- |
| High | On Windows an ordinary user could create the `ProgramData\MIDAS\agent` folder before the agent was installed. They stayed its owner, could rewrite the settings and get code to run with the rights of the system. | The agent accepts only a folder owned by the system or the administrators, sets a stranger's aside unopened, and checks at every start. The server's installer refuses a stranger's folder. |
| Medium | Whoever knew a login could use up the limit of attempts and keep its operator from signing in at all, also with a passkey. | For passkeys and recovery codes only the network of the source counts; only the password, which can be guessed, is limited per account. |
| Medium | On IPv6 the limit was for a single address, so one customer's network could make unlimited attempts. | The limit is for the /64 network. |
| Medium | With unfinished requests any number of connections could stay open at the panel's address. | Time limits for the head, the body and an idle connection; at most 256 connections per network. |
| Medium | The account of an operator who left could not be disabled, platform administration not removed, and no new codes given after a lost passkey. | Operator accounts card on the platform page, with a fresh passkey and audited. |
| Medium | The limit for directory sign-ins was above the usual lockout threshold of directories, so the customer's AD accounts could be locked from outside. | Five attempts per account in ten minutes. |
| Low | Passkey sign-in revealed whether a login exists. | A credible answer comes for unknown logins too. |
| Low | The update helper of the Linux agent accepted settings that others than root could have written, and could have followed a link exchanged at the right moment. | Only settings that root alone can write count; links and pipes are not opened. |
| Low | The agent's version text could bring a line break into the server's log. | Only visible ASCII characters are accepted. |

### For the independent reviewer

**Scope:** the server and the panel, the Windows and Linux agents, enrolment, the signalling and relay of remote support, the installers, updates and backups. Third-party software (PostgreSQL, eturnal) is out of scope except for its configuration.

**Environment:** a server apart from the pilot's production system, installed as described for [Linux](telepites-linux.md#english) or [Windows](telepites-windows.md#english); two customers, each with one Windows and one Linux device and made-up data; one account for every role. The source and all trials are public. A written engagement with scope, period and contact is needed before the review starts.

**Suggested questions**

1. Can the administrator of one customer reach anything at another?
2. Can an ordinary user of a managed device get the rights of the system through the agent, the tray program, the consent window or the installer?
3. Can somebody who holds the agent's certificate or the network, but not the server, run anything on a device?
4. Can the fresh passkey, the local consent or End be bypassed?
5. Can the trace of an operation be removed without the outside checkpoint showing it?
6. Can a false agent release be installed or an exchanged backup be restored?

**Report:** reviewer, period, commit, environment, method; for each finding a description, reproduction, impact, severity (CVSS 4.0) and advice. Findings should arrive as a private report ([SECURITY.md](../SECURITY.md#english)).

**Closing:** the same reviewer tries the fix of every critical and high finding again. A medium or low finding needs a fix or a written acceptance of the risk. The pilot (MIDAS-086) may start only after that.
