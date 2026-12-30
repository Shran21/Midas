# Agentprotokoll / Agent protocol

[English](#english)

## Magyar

2026. november 10. · MIDAS-021, MIDAS-047

Az agent egy tartós, kimenő, hitelesített kapcsolattal csatlakozik a szerverhez (PERF-01). A közös szerződés a [`shared/protocol`](../shared/protocol), a kapcsolatkezelés az [`agent/agent-core`](../agent/agent-core) csomagban van; a szerveroldal a `server/src/agent.rs`.

### Kapcsolat

- **Transzport:** WebSocket az mTLS-figyelő `/agent/connect` útvonalán ([szerverindítás](szerver.md)). Érvényes, az agent-CA-ra visszavezethető kliens-tanúsítvány nélkül a TLS-kapcsolat sem jön létre. WebSocket-frissítés nélküli kérésre a válasz 426.
- **Üzenetek:** bináris keretben egy-egy protobuf `Envelope` (prost). Egy üzenet legfeljebb 64 KiB; ezt mindkét oldal a WebSocket-rétegben is érvényesíti.
- **Jogosultság:** csak a [beiratkozáskor](beiratkozas.md) kiadott, regisztrált és vissza nem vont tanúsítvány kapcsolódhat; visszavonáskor a szerver az élő kapcsolatot bontja. Műveletet a kapcsolat önmagában nem engedélyez.

| Üzenet | Irány | Tartalom |
| --- | --- | --- |
| `Hello` | agent → szerver | támogatott verziótartomány, agentverzió (legfeljebb 64 bájt), platform (legfeljebb 32 bájt), platformképességek (legfeljebb 32, [állapotellenőrzések](allapotellenorzes.md), [gépprofil](gepprofil.md)) |
| `Welcome` | szerver → agent | egyeztetett verzió, keepalive-időköz másodpercben, szerververzió, hiteles agentkapcsolat UUID-ja; `remote.grants` mellett az ügyfél/gép azonosítója és a kapcsolat publikus ellenőrzőkulcsa |
| `SessionRequest` / `SessionReport` | szerver ↔ agent | Kérésre felderített Windows-munkamenetek, egyszeri kérés- és kapcsolat-azonosító; csak `remote.sessions` képességgel. [Szerződés és korlátok](felugyelet-nelkuli-hozzaferes.md#windows-munkamenetek-lekérdezése). |
| `RemotePrepare` / `RemoteChallenge` | szerver → agent, illetve vissza | konkrét cél, kezelő és jogok; az agent egyszeri kihívása és friss natív jelenlétmegfigyelése |
| `RemoteDeliver` / `RemoteAck` | szerver → agent, illetve vissza | aláírt engedély és a natív végrehajtónak történő átadás eredménye; nem média-kapcsolati visszaigazolás |
| `RemoteRevoke` | szerver → agent | az adott kéréshez tartozó függő vagy átadott engedély visszavonása |
| `Reject` | szerver → agent | ok (`UNSUPPORTED_VERSION`, `INVALID_HELLO`) és a szerver által támogatott tartomány; utána a szerver bont |
| `Ping` / `Pong` | mindkét irány | élőség-ellenőrzés véletlen azonosítóval |
| `DirectoryAssignment` / `DirectoryReport` | szerver → kijelölt connector, illetve vissza | címtár-olvasási feladat és a vizsgálatot lezáró eredmény ([címtár-connector](cimtar-connector.md)) |
| `DirectoryChunk` | kijelölt connector → szerver | a határon belüli számítógép-objektumok darabja a jelentés előtt |
| `MetricsBatch` / `MetricsAck` | agent → szerver, illetve vissza | legfeljebb 60 perces minta és a tárolás utáni nyugta ([metrikák](metrikak.md)) |
| `InventoryUpdate` / `InventoryAck` | agent → szerver, illetve vissza | teljes leltár vagy változáscsomag darabja és a nyugta ([leltár](leltar.md)) |
| `HealthReport` / `HealthAck` | agent → szerver, illetve vissza | az ellenőrzések legutóbbi eredménye és a tárolás utáni nyugta ([állapotellenőrzések](allapotellenorzes.md)) |
| `PolicyAssignment` | szerver → agent | az eszköz öröklés utáni, érvényes beállításai; kapcsolódáskor és változáskor ([szabályzatok](szabalyzatok.md)) |
| `RefreshRequest` | szerver → agent | a technikus friss adatot kért: az agent azonnal ellenőriz, változatlan eredményt is küld, és leltárt gyűjt ([eszközoldal](eszkozoldal.md)) |

### Verziók és kompatibilitás

- Az agent első üzenete a `Hello`; a szerver 10 másodpercen belül várja. A szerver a két tartomány **legmagasabb közös verzióját** választja, és ez a kapcsolat végéig érvényes.
- Közös verzió hiányában a szerver `Reject` üzenetben megadja a saját tartományát, így a hiba oka az agent oldalán is látható. Az agent ekkor a leghosszabb várakozási idővel próbálkozik újra, mert a helyzetet jellemzően szerver- vagy agentfrissítés oldja meg.
- **Kompatibilis változás** (új, opcionális mező vagy új üzenettípus) nem emel verziót: a fogadó az ismeretlen mezőt és üzenettípust figyelmen kívül hagyja. Meglévő mező jelentésének megváltoztatása vagy eltávolítása új verziót igényel; a szervernek átmenetileg a régit is támogatnia kell, amíg az agentek frissülnek.
- A jelenlegi kiadás az 1-es verziót beszéli.

### Élőség és újracsatlakozás

- A szerver a `Welcome` üzenetben adja meg a keepalive-időközt (alapértelmezés 30 s; az agent 1–300 s közé korlátozza). Az agent ennyi időnként `Ping` üzenetet küld. Ha a következő időpontig nem érkezik `Pong`, a kapcsolatot elveszettnek tekinti. Így egy néma hálózati kiesést legfeljebb két időközön belül észlel.
- A szerver bontja azt a kapcsolatot, amelyen három időköznyi ideig nem érkezik üzenet.
- Minden küldés időkorláthoz kötött, így a beragadt küldőpuffer is kiesésnek számít, és nem tartja fel a leállítást.
- Kiesés után az agent önállóan újracsatlakozik. A várakozás exponenciálisan nő 1 másodperctől 5 percig, a véletlen szórás az adott lépés felső felében van, hogy egy egyszerre leszakadt flotta ne egy ütemben térjen vissza. Legalább 60 másodpercig stabil kapcsolat után a várakozás újra a legrövidebbről indul.
- Minden feloldott címet külön időkorláttal próbál; Windowson az elutasított kapcsolat kb. 2 másodperc újrapróbálás után hiúsul meg, ez nem akadályozhatja a következő címet.
- Az agent állapota (`Connecting`, `Connected`, `Waiting` okkal és várakozási idővel, `Stopped`) figyelhető; a későbbi állapotnézet és tálcaikon (MIDAS-034) erre épülhet.

### Ellenőrzés

A `server/tests/agent_protocol.rs` valódi mTLS-kapcsolaton igazolja:

- eltérő támogatott tartományok (1–2 és 1–1, 1–2 és 2–3, 2–3 és 1–2) a legmagasabb közös verzión kapcsolódnak, és több keepalive-cikluson át üzenetet váltanak;
- közös verzió hiányában az agent a szerver tartományát tartalmazó elutasítást kap;
- hibás első üzenetet, érvénytelen tartományt és túl hosszú mezőt a szerver elutasít, majd bont;
- a néma kapcsolatot a szerver három időköz után bontja;
- megszakított, majd visszaállított hálózat után, valamint elnémuló kapcsolatnál az agent beavatkozás nélkül újracsatlakozik;
- a leállítás akkor is azonnali, ha a szerver a kézfogás közben nem válaszol.

A `shared/protocol` egységtesztjei az egyeztetést, az újabb mezők és üzenettípusok tűrését és a méretkorlátot, az `agent/agent-core` tesztjei a várakozási idő növekedését, felső korlátját és szórását vizsgálják.

### Ismert korlátok

- A Windows-szolgáltatás és a Linux-csomag, amelyek az agent-core kapcsolatát futtatják, a MIDAS-023 és a MIDAS-024 része.
- A kliens HTTP/1.1-es WebSocket-frissítést használ; a HTTP/2-n keresztüli WebSocket nem cél.

A [szkriptfuttatás](szkriptek.md) opcionális v1-bővítés: Envelope 31–38, Welcome 6. mező. A `scripts.run` képességet az agent csak bekapcsolt `scripts` beállítással hirdeti. A szkript szövege legfeljebb 32 KiB-os darabokban érkezik. A `scripts.state` képességű agent tartósan feljegyzi a futásokat: a szerver a 39. mezővel kérdezi le egy korábbi futás állapotát, az agent a 40.-kel válaszol. Már ismert futás bejelentésére kihívás helyett szintén ezt küldi.

Az [újraindítás](karbantartas.md#újraindítás) szintén opcionális v1-bővítés: Envelope 41–45, Welcome 7. mező, `restarts.run` képesség bekapcsolt `restarts` beállítással. A Hello 6. mezője az operációs rendszer futási ideje másodpercben. A [Windows-frissítések](frissitesek.md) bővítése: Envelope 46–51, Welcome 8. mező, `patches.install` képesség bekapcsolt `updates` vagy `applications` beállítással; a hiányzó frissítések listája 40 tételes részekben érkezik, forrásonként az elérhetőség állapotával. A [telepítőcsomagok](csomagok.md) hozzárendelése az 52. mező, a `packages.install` képességgel; a fájl a `GET /agent/packages/{sha256}` végponton, a gép tanúsítványával tölthető le.

A munkamenet-lekérdezés a v1 protokoll opcionális bővítése: az Envelope 17/18 mezőjét és a Welcome 4. mezőjét használja. Képességjelzés nélkül a szerver nem küld ilyen kérést; hiányzó vagy hibás kapcsolat-azonosítóval az agent nem végez megfigyelést.

Az engedélycsatorna szintén opcionális v1-bővítés: Envelope 19–23, Welcome 5. mező. A `remote.grants` képességet csak a külön bekötött, megbízható natív végrehajtó mellett hirdeti az agent; a Windows-szolgáltatás a `remote_support` beállítás bekapcsolásakor, a Linux-szolgáltatás nem. Felügyelt kérésnél az előkészítés a helyi jóváhagyás adatait is viszi (Prepare 7. mező: kezelő- és ügyfélnév, válaszidő), a kihívás pedig a helyi választ (Challenge 4. mező); régebbi agent ezt nem ismeri, ezért a szerver a kérést nem elérhetőnek veszi. Aktív, visszaigazolt engedélynél a szerver a böngésző WebRTC-ajánlatát (Envelope 24, `MediaOffer`) továbbítja, az agent válasza az Envelope 25 (`MediaAnswer`); üres válasz elutasítást jelent ([képátvitel](tavsegitesi-kep.md)). Régi szerver mellett a monitorozás tovább működhet e csatorna nélkül. A kulcs és az azonosítók mTLS-en érkeznek, a fogadó a saját beiratkozási azonosságával egyezteti őket. Az engedély helyi érvényességét a kérés beérkezésekor induló monoton időmérés korlátozza; a visszavonás és kapcsolatvesztés nem hagyhat újraaktiválható kérést. [Teljes folyamat, audit és integrációs határok](tavsegitesi-felhatalmazas.md).

## English

November 10, 2026 · MIDAS-021, MIDAS-047

The agent connects to the server over one persistent, outbound, authenticated connection (PERF-01). The shared contract lives in [`shared/protocol`](../shared/protocol), connection handling in [`agent/agent-core`](../agent/agent-core), and the server side in `server/src/agent.rs`.

### Connection

- **Transport:** WebSocket on the mTLS listener at `/agent/connect` ([server startup](szerver.md#english)). Without a valid client certificate chaining to the agent CA, not even the TLS session is established. A request without a WebSocket upgrade receives 426.
- **Messages:** one protobuf `Envelope` (prost) per binary frame. A message is at most 64 KiB, also enforced by both sides at the WebSocket layer.
- **Authorization:** only a registered, unrevoked certificate issued at [enrollment](beiratkozas.md#english) may connect; revocation closes the live connection. The session alone authorizes no operation.

| Message | Direction | Content |
| --- | --- | --- |
| `Hello` | agent → server | supported version range, agent version (at most 64 bytes), platform (at most 32 bytes), platform capabilities (at most 32, [health checks](allapotellenorzes.md#english), [host profile](gepprofil.md#english)) |
| `Welcome` | server → agent | negotiated version, keepalive interval in seconds, server version, authenticated agent-connection UUID; with `remote.grants`, tenant/device IDs and the connection public verification key |
| `SessionRequest` / `SessionReport` | server ↔ agent | On-demand Windows session discovery with one-use request and connection identifiers; requires `remote.sessions`. [Contract and limits](felugyelet-nelkuli-hozzaferes.md#querying-windows-sessions). |
| `RemotePrepare` / `RemoteChallenge` | server → agent and back | exact target, operator and rights; agent-generated single-use challenge and fresh native presence observation |
| `RemoteDeliver` / `RemoteAck` | server → agent and back | signed grant and native handoff result; not a media-session acknowledgement |
| `RemoteRevoke` | server → agent | revokes pending or handed-off authority for the specified request |
| `Reject` | server → agent | reason (`UNSUPPORTED_VERSION`, `INVALID_HELLO`) and the server's supported range; the server then closes |
| `Ping` / `Pong` | both directions | liveness check with a random identifier |
| `DirectoryAssignment` / `DirectoryReport` | server → designated connector and back | directory read task and the result that closes the scan ([directory connector](cimtar-connector.md#english)) |
| `DirectoryChunk` | designated connector → server | a part of the computer objects inside the boundary, before the report |
| `MetricsBatch` / `MetricsAck` | agent → server and back | up to 60 minute samples and the acknowledgement after storage ([metrics](metrikak.md#english)) |
| `InventoryUpdate` / `InventoryAck` | agent → server and back | a chunk of a full inventory or change set and its acknowledgement ([inventory](leltar.md#english)) |
| `HealthReport` / `HealthAck` | agent → server and back | the latest check results and the acknowledgement after storage ([health checks](allapotellenorzes.md#english)) |
| `PolicyAssignment` | server → agent | the device's effective settings after inheritance; on connecting and on change ([policies](szabalyzatok.md#english)) |
| `RefreshRequest` | server → agent | an operator asked for current data: the agent checks at once, sends even an unchanged result and collects its inventory ([device pages](eszkozoldal.md#english)) |

### Versions and compatibility

- The agent's first message is `Hello`, expected within 10 seconds. The server picks the **highest version both ranges contain**, which stays in force for the session.
- Without a common version, the server's `Reject` carries its own range, so the agent can report why it failed. The agent then retries after the longest delay, because a server or agent update usually resolves the mismatch.
- **Compatible changes** (a new optional field or message type) keep the version: receivers ignore unknown fields and message types. Changing or removing the meaning of an existing field needs a new version, and the server must keep supporting the old one while agents update.
- The current release speaks version 1.

### Liveness and reconnection

- The server sets the keepalive interval in `Welcome` (default 30 s; the agent bounds it to 1–300 s). The agent sends a `Ping` every interval and treats the connection as lost if no `Pong` arrives by the next one, so silent network loss is detected within two intervals.
- The server closes a session that has been silent for three intervals.
- Every send is time-bounded, so a stalled send buffer counts as a loss and cannot delay stopping.
- After a loss the agent reconnects on its own. The delay doubles from 1 second up to 5 minutes, with jitter in the upper half of each step so a fleet disconnected at the same moment does not return in lockstep. After at least 60 seconds of stable connection the delay starts again from the shortest step.
- Each resolved address has its own time limit; on Windows a refused connection fails only after about two seconds of retries, which must not starve the next address.
- The agent status (`Connecting`, `Connected`, `Waiting` with reason and delay, `Stopped`) is observable; the later status view and tray icon (MIDAS-034) can build on it.

### Verification

`server/tests/agent_protocol.rs` verifies over real mTLS that:

- different supported ranges (1–2 with 1–1, 1–2 with 2–3, 2–3 with 1–2) connect on the highest common version and keep exchanging messages over several keepalive cycles;
- without a common version the agent receives a refusal carrying the server's range;
- the server refuses and closes on a wrong first message, an invalid range or an oversized field;
- the server closes a silent session after three intervals;
- the agent reconnects unaided after the network is cut and restored, and after the connection goes silent;
- stopping is immediate even when the server stays silent during the handshake.

Unit tests in `shared/protocol` cover negotiation, tolerance of newer fields and message types and the size limit; tests in `agent/agent-core` cover delay growth, its cap and jitter.

### Known limits

- The Windows service and Linux package that run the agent-core connection belong to MIDAS-023 and MIDAS-024.
- The client uses an HTTP/1.1 WebSocket upgrade; WebSocket over HTTP/2 is not a goal.

Session discovery is an optional v1 extension using Envelope fields 17/18 and Welcome field 4. Without the capability the server sends no query; without a valid connection identifier the agent performs no observation.

[Script runs](szkriptek.md#english) are an optional v1 extension: Envelope fields 31–38 and Welcome field 6. The agent advertises `scripts.run` only when its `scripts` setting is on. The script's text arrives in pieces of at most 32 KiB. An agent with the `scripts.state` capability records its runs durably: the server asks for the state of an earlier run with field 39 and the agent answers with field 40. It sends the same answer, instead of a challenge, when a run it already knows is announced.

[Restarts](karbantartas.md#restart) are also an optional v1 extension: Envelope fields 41–45, Welcome field 7, and the `restarts.run` capability when the `restarts` setting is on. Hello field 6 is the uptime of the operating system in seconds. [Windows updates](frissitesek.md#english) add Envelope fields 46–51, Welcome field 8, and the `patches.install` capability when the `updates` or `applications` setting is on; the list of missing updates arrives in parts of 40, with the availability of each source. [Installer packages](csomagok.md#english) are assigned with field 52 and the `packages.install` capability; the file is downloaded from `GET /agent/packages/{sha256}` with the device's certificate.

The grant channel is another optional v1 extension: Envelope fields 19–23 and Welcome field 5. Only an agent with an explicitly wired trusted native backend advertises `remote.grants`: the Windows service when the `remote_support` setting is on, the Linux service never. For an attended request the prepare message also carries the local consent details (Prepare field 7: operator and customer names, answer time), and the challenge carries the local answer (Challenge field 4); an older agent does not know them, so the server treats the request as unavailable. For an active, acknowledged grant the server passes the browser's WebRTC offer on (Envelope 24, `MediaOffer`), and the agent answers with Envelope 25 (`MediaAnswer`); an empty answer means refusal ([video](tavsegitesi-kep.md#english)). Monitoring may continue against an older server without this channel. The key and identity arrive over mTLS and must match the receiver's enrolled identity. A monotonic timer started on request receipt bounds local grant lifetime; cancellation and transport loss must leave no request that can reactivate. [Full flow, audit and integration boundaries](tavsegitesi-felhatalmazas.md#english).
