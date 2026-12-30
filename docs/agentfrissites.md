# Agentfrissítés / Agent updates

[English](#english)

## Magyar

2026. december 30. · MIDAS-078 · SEC-06

A MIDAS a saját agentjeit a szerveren át frissíti: előbb a tesztgépeket, majd a pilotot, végül az összes gépet. Az agent csak a kiadó által aláírt csomagot fogadja el, és ha az új verzió nem működik, magától visszaáll az előzőre.

> Kiadói kulcs és kiadás még nincs. A kulcsot a tulajdonos hozza létre; addig a forrásból, kulcs nélkül épített agent és szerver nem frissít semmit.

### Ki miért felel?

| Szereplő | Feladat |
| --- | --- |
| Kiadó | aláírja a kiadást; a kulcsa nincs a szerveren |
| Platformadminisztrátor | feltölti és körönként továbblépteti, vagy leállítja |
| Ügyfél adminisztrátora | megadja, melyik gép melyik körben van |
| Agent | ellenőrzi az aláírást, telepít, bizonyítás híján visszaáll |

A szerver csak továbbítja a kiadást. Egy feltört szerver ezért sem tud idegen programot az agentek helyére tenni.

### Kiadás

A kiadás egy aláírt leírás és telepítők: `.msi`, `.deb`, `.rpm`. A leírásban szerepel a verzió, minden fájl mérete és SHA-256 összege, valamint a legrégebbi verzió, amelyre vissza szabad állni. A `midas-release` program sosem kapja meg a kulcsot: kiírja, mit kell aláírni, majd ellenőrzi az eredményt.

```bash
midas-release describe --version 0.2.0 --rollback-to 0.1.0 --created-at 2026-12-31T10:00:00Z \
  --output release midas-agent-0.2.0.msi midas-agent_0.2.0-1_amd64.deb midas-agent-0.2.0-1.x86_64.rpm
# A release/release.to-sign fájlt a kulcs őrzési helyén kell aláírni (Ed25519), például OpenSSL-lel:
openssl pkeyutl -sign -rawin -inkey kulcs.pem -in release/release.to-sign -out release/release.sig
midas-release seal --description release/release.json --signature release/release.sig --key <nyilvános kulcs> --output 0.2.0.release
```

Fordításkor két környezeti változó számít, az agentnél és a szervernél is:

| Változó | Tartalom |
| --- | --- |
| `MIDAS_RELEASE_KEYS` | az elfogadott nyilvános kulcsok, base64, vesszővel elválasztva; kulcscserénél kettő |
| `MIDAS_RELEASE_SIGNER` | a [Windows-aláírás](kodalairas.md) tanúsítványán szereplő név; csak az agentnél |

### Terítés

1. **Kör beállítása.** Az Automatizálás oldalon az ügyfélnek, telephelynek vagy csoportnak megadható: tesztgép, pilot vagy a többi. Alapból minden gép az utolsó körben van.
2. **Feltöltés.** Az Ügyfelek oldalon, a `.release` fájl és a telepítők együtt.
3. **Továbbléptetés.** Tesztgépek → pilot → mindenki. Mindegyik külön döntés, friss passkey-belépéssel.

Egyszerre legfeljebb öt gép, nagyobb flottánál a gépek tizede frissül. A gép vár, ha távsegítés, terminál, szkript vagy más telepítés fut rajta, szerver csak [karbantartási ablakban](karbantartas.md) frissül, ablak nélkül sosem. [Vészleállítás](veszleallitas.md) alatt nem indul frissítés. A kártya kiírja, hány gép mire vár.

Csak az a gép frissíthető, amelynek a jelenlegi verziója is fent van a szerveren, mert a visszaálláshoz annak a csomagja kell. A kártya mutatja a hiányzó verziókat.

### Mi történik a gépen?

1. Az agent a saját, tanúsítvánnyal védett kapcsolatán letölti az új és a jelenlegi verzió csomagját.
2. Ellenőrzi a kiadó aláírását, a verziót, a platformot, a méretet és az ujjlenyomatot. Régebbi vagy azonos verziót nem fogad el. Windowson a telepítő digitális aláírását is, a kiadó nevével.
3. Beütemezi a visszaállást: Windowson ütemezett feladat, Linuxon systemd-timer. Ez a régi program másolatát indítja, ezért akkor is működik, ha az új el sem indul.
4. Elindítja a telepítőt. A beállítások és az azonosító megmaradnak.
5. Ha az új agent két percig kapcsolatban van a szerverrel, a visszaállás törlődik. Ha 15 percen belül ez nem sikerül, visszakerül az előző verzió. Ha a visszaállítás megszakad, tízpercenként újra megpróbálja, amíg az előző verzió a helyére nem kerül.

Linuxon az agent fiókja semmit sem telepíthet. A letöltött csomagot egy root segéd (`midas-agent-update.socket`) másolja csak root által írható mappába, ott újra ellenőrzi, és onnan telepíti.

A gép rendszergazdája az agent `config.json` fájljában kikapcsolhatja: `"agent_updates": false`.

### Mikor áll le egy kiadás?

- Tesztgépeken már egyetlen hiba után.
- A pilotban és a többi gépen legalább két hiba után, ha a kipróbált gépek legalább 5%-a hibázott.
- Hiba az elutasított csomag, a sikertelen telepítés, a visszaállás, és ha a gép egy órán belül nem jelentkezik vissza.

A leállított kiadás nem indítható újra; a javítás új verziószámot kap. Minden lépés auditba kerül: `agent.release_add`, `agent.release_stage`, `agent.update_offer`, `agent.update_end`.

### API

| Végpont | Művelet |
| --- | --- |
| `GET`, `POST /api/platform/agent-releases` | kiadások és futó verziók, új kiadás |
| `PUT …/{verzió}/{platform}/parts/{n}` | 8 MiB-os részlet; az utolsó után a szerver ellenőrzi a fájlt |
| `POST …/{verzió}/stage` | `test`, `pilot`, `all` vagy `stopped` |
| `PUT`, `DELETE /api/tenants/{id}/policies/{szint}/{azonosító}/agent.ring` | kör: 0 teszt, 1 pilot, 2 a többi |

### Mit igazol a CI?

- **Valódi agenttel** hat Linux-rendszeren és két Windows Serveren: sikeres frissítés; idegen aláírású kiadás elutasítása, pedig a szerver továbbította; olyan kiadás, amely elindul, de nem éri el a szervert: a gép visszaáll, a kiadás leáll.
- **Az adatbázis-próbában** nyolc géppel: körök, legfeljebb öt egyszerre, vészleállítás, jogosultságok, hibás és kicserélt fájl.
- **Egységtesztekben:** módosított leírás, elavult kiadás, tiltott visszaállás, megszakadt telepítés.

A CI eldobható kulccsal dolgozik, és a próbaverziókban rövidebb a várakozás. Valódi kiadással, a mindennapi gépeken végzett próba a [végső ellenőrzés](vegso-ellenorzes.md) része.

## English

December 30, 2026 · MIDAS-078 · SEC-06

MIDAS updates its own agents through the server: the test devices first, then the pilot, and every device in the end. The agent accepts only a package signed by the publisher, and when the new version does not work it returns to the one before by itself.

> There is no publisher's key and no release yet. The owner creates the key; until then an agent and a server built from the source without one update nothing.

### Who is responsible for what?

| Party | Task |
| --- | --- |
| Publisher | signs the release; the key is not on the server |
| Platform administrator | uploads it and sends it one ring further, or stops it |
| Customer's administrator | decides which device is in which ring |
| Agent | checks the signature, installs, and returns without a proof |

The server only passes the release on. Even a broken-into server cannot put a foreign program in the agents' place.

### A release

A release is a signed description and installers: `.msi`, `.deb`, `.rpm`. The description has the version, the size and SHA-256 checksum of every file, and the oldest version a device may return to. The `midas-release` program never receives the key: it writes down what has to be signed, then checks the result. The commands are shown above.

Two environment variables matter when building, both the agent and the server:

| Variable | Content |
| --- | --- |
| `MIDAS_RELEASE_KEYS` | the accepted public keys in base64, separated by commas; two while a key is being replaced |
| `MIDAS_RELEASE_SIGNER` | the name on the certificate of the [Windows signature](kodalairas.md#english); for the agent only |

### Roll-out

1. **Setting the ring.** On the Automation page a customer, site or group can be set to test devices, pilot or the others. By default every device is in the last ring.
2. **Upload.** On the Customers page, the `.release` file together with the installers.
3. **Moving on.** Test devices → pilot → everybody. Each is a separate decision with a fresh passkey sign-in.

At most five devices, or a tenth of a larger fleet, update at the same time. A device waits while remote support, a terminal, a script or another installation is under way on it; a server updates only in its [maintenance window](karbantartas.md#english), and never without one. No update starts during an [emergency stop](veszleallitas.md#english). The card tells how many devices wait for what.

Only a device whose present version is on the server as well can be updated, because the way back needs that package. The card shows the missing versions.

### What happens on the device?

1. Over its own certificate-protected connection the agent downloads the packages of the new and of the present version.
2. It checks the publisher's signature, the version, platform, size and checksum. It accepts no older and no equal version. On Windows it also checks the digital signature of the installer, with the publisher's name.
3. It arranges the return: a scheduled task on Windows, a systemd timer on Linux. This starts a copy of the old program, so it works even if the new one does not start at all.
4. It starts the installer. The settings and the identity stay.
5. Once the new agent has been connected to the server for two minutes, the return is cancelled. If that does not happen within 15 minutes, the previous version is put back. If the return is interrupted, it is tried again every ten minutes until the previous version is in place.

On Linux the agent's account may not install anything. A root helper (`midas-agent-update.socket`) copies the downloaded package into a folder only root can write to, checks it again there, and installs it from there.

The administrator of a device can turn this off in the agent's `config.json`: `"agent_updates": false`.

### When does a release stop?

- On the test devices after a single failure.
- In the pilot and on the other devices after at least two failures, when at least 5% of the devices that tried it failed.
- A failure is a refused package, a failed installation, a return, and a device that does not come back within an hour.

A stopped release cannot be started again; the correction gets a new version number. Every step is audited: `agent.release_add`, `agent.release_stage`, `agent.update_offer`, `agent.update_end`.

### API

| Endpoint | Operation |
| --- | --- |
| `GET`, `POST /api/platform/agent-releases` | releases and versions in use, new release |
| `PUT …/{version}/{platform}/parts/{n}` | part of 8 MiB; after the last one the server checks the file |
| `POST …/{version}/stage` | `test`, `pilot`, `all` or `stopped` |
| `PUT`, `DELETE /api/tenants/{id}/policies/{level}/{id}/agent.ring` | ring: 0 test, 1 pilot, 2 the others |

### What does CI verify?

- **With a real agent** on six Linux systems and two Windows Servers: a successful update; a release with a foreign signature refused although the server passed it on; a release that starts but never reaches the server: the device returns and the release stops.
- **In the database trial** with eight devices: rings, at most five at once, emergency stop, rights, a broken and an exchanged file.
- **In unit tests:** a changed description, a stale release, a return that is not allowed, an interrupted installation.

CI works with a throwaway key, and the trial versions wait for a shorter time. The trial with a real release on everyday devices is part of the [final verification](vegso-ellenorzes.md#english).
