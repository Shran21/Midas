# Belépés Entra ID-val és AD FS-sel / Signing in with Entra ID and AD FS

[English](#english)

## Magyar

MIDAS-093 · A kezelők a szervezetük saját bejelentkező oldalán léphetnek be. **Valódi Entra ID-val és AD FS-sel még nem próbáltuk ki**; a [végső ellenőrzés](vegso-ellenorzes.md) része.

### Hogyan működik?

1. A kezelő a belépőoldalon az **Entra ID / AD FS** módot választja, és megadja a címét. A tartomány dönti el, melyik címtárhoz kerül.
2. A szervezet oldalán lép be, a szervezet szabályai szerint (például többtényezős azonosítással). A jelszót a MIDAS nem látja.
3. Visszatérve a panelre belépett. Öt perce van rá, ugyanabban a böngészőben.

A szerepet a **csoporttagság** adja, és minden belépéskor frissül. Akinek egyik csoportja sem kap szerepet, nem léphet be. A címtáras belépés nem passkey: a kiemelt műveletekhez első belépés után saját passkeyt kell felvenni.

Ha valaki kilép a szervezettől, a futó munkamenete legkésőbb a lejáratakor ér véget. Azonnali kizáráshoz a fiókot a **Kezelői fiókok** között is le kell tiltani.

### Beállítás

Két lépésből áll, két külön joggal:

- **A címtárat platformadminisztrátor adja hozzá** az Ügyfelek oldalon, friss passkey-jel. Azért ő, mert a tartomány mindenkit ide vezet, aki beírja.
- **A csoportokhoz az ügyfél hozzáféréskezelője rendel szerepet** a Hozzáférés oldalon (`access.manage`). Csak olyan szerepet adhat, amelynek minden jogát ő maga is birtokolja.

Az átirányítási cím mindkét címtárnál: `https://<panel>/oidc/callback`.

**Entra ID**

1. Alkalmazásregisztráció, csak a saját bérlőhöz (single tenant); platform: Web, az átirányítási címmel.
2. Új titok. Jegyezd fel a lejáratát: utána senki nem tud belépni. Új titkot a **Új titok** gombbal lehet megadni.
3. Token configuration: `groups` jogcím hozzáadása, a **„Groups assigned to the application”** beállítással, és a csoportok hozzárendelése az alkalmazáshoz.
4. A panelen: kibocsátó `https://login.microsoftonline.com/<bérlőazonosító>/v2.0`; a csoport az **objektumazonosítójával**, nem a nevével.

A `common` és az `organizations` cím nem használható, mert nem egyetlen szervezetet jelöl. Aki [200-nál több csoport](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference#groups-overage-claim) tagja, annak a tokenjéből az Entra ID kihagyja a csoportokat. A MIDAS ilyenkor érthető üzenettel elutasítja a belépést, és a meglévő szerepeket nem veszi el.

**AD FS** (Windows Server 2016 vagy újabb)

1. Alkalmazáscsoport: kiszolgálóalkalmazás webes API-val, az átirányítási címmel és közös titokkal.
2. A webes API azonosítója **legyen azonos** a kiszolgálóalkalmazás ügyfél-azonosítójával. Engedélyezett hatókörök: `openid`, `profile`, `allatclaims`. Enélkül az AD FS [nem teszi a csoportokat az azonosító tokenbe](https://learn.microsoft.com/en-us/windows-server/identity/ad-fs/development/ad-fs-openid-connect-oauth-concepts).
3. Kiállítási szabályok: `upn`, `name` és a csoportok `groups` néven.
4. A panelen: kibocsátó `https://<AD FS neve>/adfs`; a csoport pontosan úgy, ahogy a szabály kiírja. Belső tanúsítványkiadónál add meg a kiadó tanúsítványát is.

A szervernek el kell érnie a címtár HTTPS-címét.

### Mi védi?

- **Ki kicsoda:** a kibocsátó és a stabil alanyazonosító (`sub`) együtt. A cím csak a fiók neve; ha egy címet másnak adnak tovább, az új tulajdonos nem jut a régi fiókba. Helyi fiókot címtáras belépés nem vehet át.
- **Ügyfélhatár:** egy címtár egyetlen ügyfélhez tartozik, és csak ott ad szerepet, akkor is, ha a csoport neve egy másik ügyfélnél is szerepel. Más tartomány címével nem lehet belépni.
- **Az a böngésző, az a belépés:** egyszer használható, a böngészőhöz kötött `state`, `nonce` és PKCE (S256). Elfogott vagy cserélt válasz nem használható.
- **A token:** csak RS256 vagy ES256 aláírás a kibocsátó saját kulcsával; a kibocsátó, a címzett, az időpont és a `nonce` egyezése kötelező.
- **A titok** titkosítva van tárolva, nem olvasható vissza, és csak a kibocsátó gépére megy el.

Egy ügyfél címtárának kezelője a csoportokon át szerepet tud adni a saját ügyfelénél. Ezért nagy jogú szerephez kevés tagú, külön csoportot válassz.

### Ellenőrzés

Egységtesztek a hibás kibocsátóra, címzettre, aláírásra, lejáratra és algoritmusra. Adatbázis-próba utánzott szolgáltatóval, két ügyféllel azonos csoportnévvel: belépés, csere a két címtár között, újra felhasznált válasz, másik böngésző, átnevezett és továbbadott cím, kihagyott és megszűnt csoport, a címtár eltávolítása.

## English

MIDAS-093 · Operators can sign in on their organisation's own page. **It has not been tried with a real Entra ID or AD FS yet**; that is part of the [final verification](vegso-ellenorzes.md#english).

### How does it work?

1. On the sign-in page the operator chooses **Entra ID / AD FS** and gives their address. The domain decides which directory they are taken to.
2. They sign in on the organisation's page, by its rules (such as multi-factor authentication). MIDAS never sees the password.
3. Back at the panel they are signed in. They have five minutes, in the same browser.

**Group membership** gives the role and is refreshed at every sign-in. Nobody can sign in when none of their groups has a role. Signing in through a directory is no passkey: privileged operations need a passkey of one's own, added after the first sign-in.

When somebody leaves the organisation, a running session ends when it expires at the latest. To shut them out at once, disable the account under **Operator accounts** too.

### Setting it up

There are two steps, with two different rights:

- **A platform administrator adds the directory** on the Customers page, with a fresh passkey, because the domain leads everybody who types it there.
- **The customer's access manager gives roles to groups** on the Access page (`access.manage`). They can only give a role whose every right they hold themselves.

The redirect address is the same for both: `https://<panel>/oidc/callback`.

**Entra ID**

1. App registration for this tenant only (single tenant); platform: Web, with the redirect address.
2. A new client secret. Note when it expires: nobody can sign in after that. Give the next one with **New secret**.
3. Token configuration: add the `groups` claim with **“Groups assigned to the application”**, and assign the groups to the application.
4. In the panel: issuer `https://login.microsoftonline.com/<tenant ID>/v2.0`; the group by its **object ID**, not its name.

The `common` and `organizations` addresses cannot be used, because they name no single organisation. Entra ID leaves the groups out of the token of anybody in [more than 200 groups](https://learn.microsoft.com/en-us/entra/identity-platform/id-token-claims-reference#groups-overage-claim). MIDAS then refuses the sign-in, says why, and does not take existing roles away.

**AD FS** (Windows Server 2016 or later)

1. Application group: server application accessing a web API, with the redirect address and a shared secret.
2. The identifier of the web API **has to be the same** as the client identifier of the server application. Permitted scopes: `openid`, `profile`, `allatclaims`. Without this AD FS [does not put the groups into the ID token](https://learn.microsoft.com/en-us/windows-server/identity/ad-fs/development/ad-fs-openid-connect-oauth-concepts).
3. Issuance rules: `upn`, `name`, and the groups under the name `groups`.
4. In the panel: issuer `https://<name of AD FS>/adfs`; the group exactly as the rule writes it. With an internal certificate authority, give its certificate too.

The server has to reach the directory's HTTPS address.

### What protects it?

- **Who is who:** issuer and stable subject (`sub`) together. The address only names the account; when an address is given to somebody else, its new owner does not get into the old account. A local account cannot be taken over by signing in through a directory.
- **Customer border:** a directory belongs to one customer and gives roles only there, even when another customer has a group of the same name. An address of another domain cannot sign in.
- **That browser, that sign-in:** `state`, `nonce` and PKCE (S256), usable once and bound to the browser. An intercepted or exchanged answer is of no use.
- **The token:** only RS256 or ES256 signatures with the issuer's own key; issuer, audience, time and `nonce` have to match.
- **The secret** is stored encrypted, cannot be read back, and goes only to the issuer's host.

Whoever runs a customer's directory can give roles at that customer through its groups. Choose a separate group with few members for a role with broad rights.

### Verification

Unit tests of a wrong issuer, audience, signature, time and algorithm. Database trial with a stand-in provider and two customers using the same group name: signing in, exchanging answers between the two directories, an answer used twice, another browser, an address renamed or given on, groups left out or gone, removing the directory.
