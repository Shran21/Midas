# Kiadás és ellenőrzése / Releases and how to check them

[English](#english)

## Magyar

2026. december 30. · MIDAS-081 · SEC-06

Minden kiadás letölthető a [GitHub kiadási oldaláról](https://github.com/Shran21/Midas/releases), a teljes forrásával, az összetevők listájával és az eredetét igazoló bizonyítékkal együtt.

> Nyilvános kiadás még nincs. A folyamat kész; a kiadói kulcs és a Windows-tanúsítvány a tulajdonos döntésére vár.

### Mi van egy kiadásban?

| Fájl | Tartalom |
| --- | --- |
| `midas-server-setup-….exe`, `midas-agent-….msi` | [aláírt](kodalairas.md) Windows-telepítők |
| `midas-quick-….exe` | aláírt program a [gyorssegítséghez](gyorssegitseg.md#üzembe-helyezés) |
| `midas-server…`, `midas-agent…` (`.deb`, `.rpm`) | Linux-csomagok |
| `install-server.sh` | a Linux-telepítés első lépése |
| `midas-…-source.tar.xz` | a kiadás teljes forrása, minden Rust-csomaggal; hálózat nélkül is lefordítható |
| `….cdx.json` | összetevők listája (SBOM, CycloneDX 1.6): szerver, agent, webpanel és a Windows-telepítő idegen részei |
| `THIRD-PARTY-NOTICES.txt` | harmadik felek licencei; a telepített csomagokban is benne van |
| `SHA256SUMS` | minden fájl ellenőrzőösszege |

### Letöltött fájl ellenőrzése

1. **Sérülés:** `sha256sum --check --ignore-missing SHA256SUMS`
2. **Eredet.** A [GitHub CLI](https://cli.github.com) igazolja, hogy a fájlt ez a repó készítette, a megadott címkéből, a kiadási folyamattal:

   ```bash
   gh attestation verify midas-server_0.2.0-1_amd64.deb --repo Shran21/Midas \
     --signer-workflow Shran21/Midas/.github/workflows/release.yml --source-ref refs/tags/v0.2.0
   ```

3. **Kiadó.** Windowson a fájl tulajdonságai között, a Digitális aláírások lapon a kiadó neve látható. Linuxon a csomagtároló [GPG-aláírását](../server/packaging/README.md) a csomagkezelő ellenőrzi.

Az eredetigazolás kulcs nélkül készül: a GitHub rövid életű tanúsítványt ad a futó folyamatnak, a bejegyzés pedig a Sigstore nyilvános naplójába kerül. Ha valaki a kiadási oldalon kicserél egy fájlt, az igazolás nem lesz érvényes rá.

### Összetevők listája

A lista a fordító által ténylegesen feloldott függőségi fából készül, külön Linuxra és Windowsra. A `required` elemek a programban vannak, az `excluded` elemek csak a fordításához kellettek. Minden Rust-csomag a lockfájlban rögzített SHA-256 összegével szerepel. A programba fordított OpenSSL külön tétel.

### Kiadás készítése

Egyszeri beállítás a repóban, a tulajdonos végzi:

| Változó vagy környezet | Tartalom |
| --- | --- |
| `MIDAS_RELEASE_KEYS` | az [agentkiadások](agentfrissites.md) nyilvános kulcsa |
| `MIDAS_WINDOWS_SIGNING` | az [aláírólépés](kodalairas.md#a-kulcs-védelme) beállítása; csak megnevezi a kulcsot |
| `MIDAS_RELEASE_SIGNER` | a Windows-tanúsítványon szereplő név |
| `release` környezet | jóváhagyóval védve, így egyetlen címke még nem ad ki semmit |

Ezután:

1. Emeld a verziót a `Cargo.toml` fájlban, és várd meg a zöld CI-t.
2. Tedd fel a címkét: `git tag -s v0.2.0 && git push origin v0.2.0`.
3. A `Release` folyamat mindent megépít, igazolja az eredetet, a saját bizonyítékát egy felhasználó módjára ellenőrzi, majd **piszkozatot** készít. Hiányzó kulcs vagy aláírás esetén megáll.
4. Nézd át a piszkozatot, írd meg a változásokat, és tedd közzé.
5. Az agentek frissítéséhez írd alá a [kiadás leírását](agentfrissites.md#kiadás) a kiadói kulccsal, és töltsd fel a szerverre.

Kézi indítással (`workflow_dispatch`) ugyanez próbaként fut le, aláírás és közzététel nélkül. Az aláíratlan fájlok nevében `unsigned` szerepel.

### Mit igazol a CI?

- Minden változásnál elkészíti az összes listát, és a CycloneDX saját eszközével ellenőrzi őket.
- A kiadási próba megépíti a teljes készletet, igazolja, majd ellenőrzi; egy megváltoztatott fájlt vissza kell utasítania.

Nem része: valódi kulccsal aláírt, közzétett kiadás. Ez a [végső ellenőrzésben](vegso-ellenorzes.md) van.

## English

December 30, 2026 · MIDAS-081 · SEC-06

Every release can be downloaded from the [releases page on GitHub](https://github.com/Shran21/Midas/releases), together with its complete source, its bill of materials and a proof of where it comes from.

> There is no public release yet. The process is ready; the publisher's key and the Windows certificate are waiting for the owner's decision.

### What is in a release?

| File | Content |
| --- | --- |
| `midas-server-setup-….exe`, `midas-agent-….msi` | [signed](kodalairas.md#english) Windows installers |
| `midas-quick-….exe` | signed program for [quick support](gyorssegitseg.md#putting-it-into-service) |
| `midas-server…`, `midas-agent…` (`.deb`, `.rpm`) | Linux packages |
| `install-server.sh` | the first step of an installation on Linux |
| `midas-…-source.tar.xz` | the complete source of the release with every Rust package; it can be built without a network |
| `….cdx.json` | bills of materials (SBOM, CycloneDX 1.6): server, agent, web panel, and other people's parts of the Windows setup |
| `THIRD-PARTY-NOTICES.txt` | licences of third parties; the installed packages have it as well |
| `SHA256SUMS` | checksum of every file |

### Checking a downloaded file

1. **Damage:** `sha256sum --check --ignore-missing SHA256SUMS`
2. **Origin.** With the command shown above the [GitHub CLI](https://cli.github.com) confirms that this repository made the file, from the given tag, with the release process.
3. **Publisher.** On Windows the Digital Signatures tab of the file's properties shows the name of the publisher. On Linux the package manager checks the [GPG signature](../server/packaging/README.md#english) of the repository.

The proof of origin needs no key: GitHub gives the running process a short-lived certificate, and the entry goes into the public log of Sigstore. If somebody exchanges a file on the releases page, the proof does not hold for it.

### Bill of materials

The list is made from the dependency tree the compiler really resolved, separately for Linux and Windows. What is `required` is in the program; what is `excluded` was only needed to build it. Every Rust package has the SHA-256 checksum pinned in the lock file. OpenSSL, which is compiled into the programs, is an entry of its own.

### Making a release

The owner sets up the repository once:

| Variable or environment | Content |
| --- | --- |
| `MIDAS_RELEASE_KEYS` | the public key of the [agent releases](agentfrissites.md#english) |
| `MIDAS_WINDOWS_SIGNING` | settings of the [signing step](kodalairas.md#protecting-the-key); they only name the key |
| `MIDAS_RELEASE_SIGNER` | the name on the Windows certificate |
| `release` environment | protected with an approver, so that a tag alone releases nothing |

Then:

1. Raise the version in `Cargo.toml` and wait for a green CI.
2. Push the tag: `git tag -s v0.2.0 && git push origin v0.2.0`.
3. The `Release` process builds everything, proves its origin, checks its own proof the way a user would, then makes a **draft**. It stops when a key or a signature is missing.
4. Look through the draft, write what has changed, and publish it.
5. To update the agents, sign the [description of the release](agentfrissites.md#a-release) with the publisher's key and upload it to the server.

Started by hand (`workflow_dispatch`), the same runs as a trial, without signatures and without publishing. The names of unsigned files say `unsigned`.

### What does CI verify?

- For every change it writes all the lists and checks them with CycloneDX's own tool.
- The trial of a release builds the complete set, proves and checks it; it has to refuse a changed file.

Not covered: a published release signed with real keys. It is in the [final verification](vegso-ellenorzes.md#english).
