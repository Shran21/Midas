import type { Problem } from "./model";

const hu = {
  title: "Telepítőcsomagok",
  hint: "Saját MSI- és EXE-telepítők. A jóváhagyott csomag a gép karbantartási ablakában, a szolgáltatás fiókjával települ. A feltöltött csomag nem módosítható.",
  empty: "Még nincs csomag a tárban.",
  off: "A szerveren nincs beállítva csomagtár. A szerver üzemeltetője a „package-dir” beállítással kapcsolhatja be.",
  add: "Csomag feltöltése",
  file: "Telepítőfájl (MSI vagy EXE)",
  name: "Név",
  version: "Verzió",
  signer: "Elvárt aláíró",
  signerHint:
    "A digitális aláírás tulajdonosának neve pontosan, ahogy a fájl tulajdonságainál látszik. Mással vagy érvénytelenül aláírt fájlt a gép nem futtat.",
  unsigned: "A fájl nincs aláírva, és így is engedélyezem",
  unsignedHint:
    "Aláírás nélkül csak a feltöltéskor számolt ujjlenyomat védi a fájlt. Csak megbízható forrásból származó telepítőnél válaszd.",
  arguments: "Argumentumok, soronként egy",
  argumentsHint: {
    msi: "Csak tulajdonság adható meg, például INSTALLDIR=C:\\Program Files\\Eszköz. A néma telepítés automatikus. Jelszót ne írj ide.",
    exe: "Itt add meg a telepítő néma kapcsolóját, például /S. Kérdésre senki nem válaszol. Jelszót ne írj ide.",
  },
  codes: "További sikeres kilépési kódok",
  codesHint: "A 0, a 3010 és az 1641 mindig sikernek számít.",
  detectName: "Név a telepített programok között",
  detectVersion: "Verzió a telepített programok között",
  detectHint:
    "Ebből tudja a rendszer, hogy a program már telepítve van. Pontosan egyeznie kell. MSI-nél ez automatikus.",
  upload: "Feltöltés",
  uploading: (percent: number) => `Feltöltés: ${percent}%`,
  checking: "Ellenőrzés…",
  cancel: "Mégse",
  added: "A csomag a tárban van. Telepítéséhez hagyd jóvá egy csoportnak.",
  problems: {
    file: "Válassz egy nem üres MSI- vagy EXE-fájlt.",
    name: "Adj meg nevet és verziót.",
    signer: "Add meg az elvárt aláírót, vagy engedélyezd az aláíratlan fájlt.",
    arguments:
      "MSI-nél minden sor NAGYBETŰS_NÉV=érték alakú tulajdonság legyen.",
    codes: "A kilépési kódok egész számok legyenek, vesszővel elválasztva.",
    detection: "EXE-nél add meg, milyen néven és verzióval jelenik meg.",
  } as Record<Problem, string>,
  refused:
    "A szerver nem fogadta el. A fájl nem érvényes telepítő, vagy valamelyik adat hibás.",
  conflict: "Ugyanez a csomag már a tárban van, vagy megtelt a tárhely.",
  signedBy: (name: string) => `aláíró: ${name}`,
  notSigned: "aláíratlan",
  archived: "archivált",
  unfinished: "félbemaradt feltöltés",
  digest: "SHA-256",
  approve: "Jóváhagyás",
  mayRestart:
    "A munkaállomások figyelmeztetés után újraindulhatnak a befejezéshez",
  archive: "Archiválás",
  discard: "Eldobás",
  archivedDone:
    "A csomag archiválva, a jóváhagyásai megszűntek. A már telepített program a gépeken marad.",
  discarded: "A félbemaradt feltöltés eldobva.",
};

const en: {
  [Key in keyof typeof hu]: (typeof hu)[Key] extends string
    ? string
    : (typeof hu)[Key];
} = {
  title: "Installer packages",
  hint: "Your own MSI and EXE installers. An approved package is installed in the device's maintenance window with the service's account. An uploaded package never changes.",
  empty: "The library has no packages yet.",
  off: 'No package library is configured on the server. The server\'s operator turns it on with the "package-dir" setting.',
  add: "Upload package",
  file: "Installer file (MSI or EXE)",
  name: "Name",
  version: "Version",
  signer: "Expected signer",
  signerHint:
    "The name on the digital signature exactly as the file's properties show it. A device does not run a file with another or an invalid signature.",
  unsigned: "The file is not signed, and I allow it anyway",
  unsignedHint:
    "Without a signature only the digest taken at the upload protects the file. Choose this only for an installer from a trusted source.",
  arguments: "Arguments, one per line",
  argumentsHint: {
    msi: "Only properties are allowed, for example INSTALLDIR=C:\\Program Files\\Tool. It installs silently by itself. Do not enter passwords here.",
    exe: "Enter the installer's silent switch here, for example /S. Nobody answers its questions. Do not enter passwords here.",
  },
  codes: "Further successful exit codes",
  codesHint: "0, 3010 and 1641 always count as success.",
  detectName: "Name among the installed programs",
  detectVersion: "Version among the installed programs",
  detectHint:
    "This tells that the program is installed already. It has to match exactly. For an MSI it is automatic.",
  upload: "Upload",
  uploading: (percent) => `Uploading: ${percent}%`,
  checking: "Checking…",
  cancel: "Cancel",
  added: "The package is in the library. Approve it for a group to install it.",
  problems: {
    file: "Choose an MSI or EXE file that is not empty.",
    name: "Enter a name and a version.",
    signer: "Enter the expected signer, or allow an unsigned file.",
    arguments: "For an MSI every line is a property like UPPERCASE_NAME=value.",
    codes: "Exit codes are whole numbers separated by commas.",
    detection: "For an EXE enter the name and version it appears with.",
  },
  refused:
    "The server did not accept it. The file is not a valid installer, or some of the data is wrong.",
  conflict: "The same package is in the library already, or the space is full.",
  signedBy: (name) => `signer: ${name}`,
  notSigned: "not signed",
  archived: "archived",
  unfinished: "unfinished upload",
  digest: "SHA-256",
  approve: "Approve",
  mayRestart: "Workstations may restart after a warning to finish it",
  archive: "Archive",
  discard: "Discard",
  archivedDone:
    "The package is archived and its approvals ended. The program stays on devices that have it.",
  discarded: "The unfinished upload is discarded.",
};

export const packageCopy = { hu, en };
