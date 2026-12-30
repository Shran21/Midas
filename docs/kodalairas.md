# Kódaláírás / Code signing

[English](#english)

## Magyar

2026. december 30. · MIDAS-077 · SEC-06

A MIDAS saját Windows-programjai és telepítői Authenticode-aláírást és időbélyeget kapnak. Az aláírás igazolja, ki adta ki a fájlt, és hogy azóta nem változott. Az időbélyeg miatt a tanúsítvány lejárta után is érvényes marad.

> Kiadásra használható tanúsítvány még nincs, ezért aláírt kiadás sincs. Az aláírás teljes folyamatát a CI eldobható tanúsítvánnyal próbálja ki. A tanúsítvány kiválasztása és megrendelése tulajdonosi döntés.

### Mi kap aláírást?

| Fájl | Hol |
| --- | --- |
| `midas-agent.exe`, `midas-tray.exe` | az agent MSI-jében |
| `midas-server.exe`, `midas-setup.exe` | a szerver MSI-jében |
| a két MSI | önállóan is |
| a `setup.exe` motorja és maga a `setup.exe` | a motor marad a gépen, az eltávolításhoz |

A csomagban lévő idegen fájlokat nem a MIDAS írja alá. A Microsoft futtatókörnyezetének aláírását a csomagépítés ellenőrzi. A PostgreSQL és az eturnal fájljait a kiadójuk nem írja alá; ezeket a rögzített SHA-256 összegük azonosítja ([Windows-telepítő](telepites-windows.md#mit-tartalmaz-a-telepítő)). Linuxon a csomagtároló indexe és az RPM-csomagok GPG-aláírást kapnak ([csomagok](../server/packaging/README.md)).

### A kulcs védelme

Az aláírólépés (`.github/scripts/signing.py`) soha nem kapja meg a kulcsot, csak a nevét: egy tanúsítványtárban vagy hardverkulcson lévő tanúsítvány ujjlenyomatát, vagy egy aláírószolgáltatás beállítását. Kulcsfájlt és jelszót nem fogad el. Minden aláírás után ellenőrzi, hogy a fájl érvényes, a várt kiadótól származik, és van időbélyege; enélkül a csomagépítés leáll.

```json
{
  "key": ["/dlib", "C:\\signing\\Azure.CodeSigning.Dlib.dll", "/dmdf", "C:\\signing\\metadata.json"],
  "timestamp": "http://timestamp.acs.microsoft.com",
  "publisher": "CN=..., O=..., C=HU"
}
```

```powershell
python .github/scripts/build-windows-setup.py --programs target/release --output target/midas-server-setup.exe --signing signing.json
python .github/scripts/check-msi.py --signing signing.json
python .github/scripts/signing.py verify --publisher "CN=..., O=..., C=HU" target/midas-server-setup.exe
```

### Választható aláírók

| Lehetőség | Kulcs helye | Kinek? | A kiadó neve |
| --- | --- | --- | --- |
| [Azure Artifact Signing](https://learn.microsoft.com/azure/artifact-signing/overview) | a szolgáltató FIPS 140-3 szerinti hardverében | EU-ban bejegyzett cég; magyar magánszemély nem | a cég |
| [SignPath Foundation](https://signpath.org/terms) | a szolgáltató hardverében | nyílt forrású projekt, díjmentesen, elbírálás után; minden kiadást kézzel kell jóváhagyni | SignPath Foundation |
| OV-tanúsítvány hitelesítésszolgáltatótól | hardverkulcson vagy a szolgáltatónál | cég vagy magánszemély, éves díjért | a cég vagy a személy |

A források 2026. december 30-i állapota szerint. Mindhárom ugyanazzal az aláírólépéssel használható.

### SmartScreen

A Windows figyelmeztetése a fájl és a kiadó **hírnevétől** függ, nem csak az aláírástól. Új tanúsítvánnyal eleinte aláírt fájlnál is megjelenhet; a hírnév hetek alatt, sok telepítéssel épül. A drágább EV-tanúsítvány [ma már nem kerüli meg](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation). Ezért minden kiadást ugyanazzal a kiadói névvel kell aláírni, és a kész fájl már nem változhat.

### Mit igazol a CI?

Minden változásnál nem exportálható kulcsú, csak azon a gépen megbízható tanúsítvánnyal aláírja a két MSI-t, a négy programot és a `setup.exe` fájlokat, valódi időbélyeggel. Elutasítja az aláíratlan fájlt, az aláírás után megváltoztatott fájlt, az idegen kiadót, a kulcsfájlt és az időbélyeg hiányát. A telepítési próba a feltelepült programokon is megnézi az aláírást.

Nem része: valódi tanúsítvány, letöltés a nyilvános kiadási oldalról, SmartScreen- és vírusirtó-fogadtatás. Ezek a [végső ellenőrzésben](vegso-ellenorzes.md) vannak.

## English

December 30, 2026 · MIDAS-077 · SEC-06

MIDAS's own Windows programs and installers carry an Authenticode signature and a timestamp. The signature shows who published a file and that it has not changed since. The timestamp keeps it valid after the certificate has expired.

> There is no certificate for releases yet, so there is no signed release either. CI tries the whole signing process with a throwaway certificate. Choosing and ordering the certificate is the owner's decision.

### What is signed?

| File | Where |
| --- | --- |
| `midas-agent.exe`, `midas-tray.exe` | in the agent's MSI |
| `midas-server.exe`, `midas-setup.exe` | in the server's MSI |
| both MSI packages | also on their own |
| the engine of `setup.exe`, and `setup.exe` itself | the engine stays on the machine for removal |

MIDAS does not sign other people's files in the package. The package build checks the signature of Microsoft's runtime. The publishers of PostgreSQL and eturnal do not sign their files; these are identified by their pinned SHA-256 checksums ([Windows installer](telepites-windows.md#what-is-in-the-installer)). On Linux the repository index and the RPM packages carry a GPG signature ([packages](../server/packaging/README.md#english)).

### Protecting the key

The signing step (`.github/scripts/signing.py`) never receives the key, only its name: the thumbprint of a certificate in a store or on a hardware token, or the settings of a signing service. It accepts no key file and no password. After every signature it checks that the file is valid, comes from the expected publisher and has a timestamp; otherwise the package build stops. The commands and the settings file are shown above.

### Possible signers

| Option | Where the key is | For whom? | Name of the publisher |
| --- | --- | --- | --- |
| [Azure Artifact Signing](https://learn.microsoft.com/azure/artifact-signing/overview) | in the provider's FIPS 140-3 hardware | a company registered in the EU; not an individual in Hungary | the company |
| [SignPath Foundation](https://signpath.org/terms) | in the provider's hardware | an open-source project, free of charge after a review; every release has to be approved by hand | SignPath Foundation |
| OV certificate from a certificate authority | on a hardware token or at the provider | a company or an individual, for a yearly fee | the company or the person |

According to the sources as of December 30, 2026. All three work with the same signing step.

### SmartScreen

The warning of Windows depends on the **reputation** of the file and its publisher, not only on the signature. With a new certificate it may appear for a signed file as well at first; reputation builds over weeks and many installations. The more expensive EV certificate [no longer bypasses it](https://learn.microsoft.com/windows/apps/package-and-deploy/smartscreen-reputation). Every release therefore has to be signed under the same publisher name, and a finished file must not change any more.

### What does CI verify?

For every change it signs both MSI packages, the four programs and the `setup.exe` files with a certificate whose key cannot be exported and which only that machine trusts, with a real timestamp. It refuses an unsigned file, a file changed after signing, another publisher, a key file and a missing timestamp. The installation trial also looks at the signatures of the installed programs.

Not covered: a real certificate, downloading from the public release page, and how SmartScreen and antivirus programs receive the files. They are in the [final verification](vegso-ellenorzes.md#english).
