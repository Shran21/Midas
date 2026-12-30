import type { Language } from "../i18n";

/** Texts of a found item: what was looked at, and what its code means. */
type Items = Record<string, { name: string; codes: Record<string, string> }>;

const itemsHu: Items = {
  device: {
    name: "Célgép",
    codes: {
      offline: "a gép nem érhető el",
      not_enabled: "a gépen nincs engedélyezve a tartományba léptetés",
      busy: "a gépen most más háttérművelet fut",
      no_answer: "a gép nem válaszolt",
    },
  },
  edition: {
    name: "Windows-kiadás",
    codes: {
      fits: "beléptethető",
      home: "ez a kiadás nem léptethető tartományba",
    },
  },
  membership: {
    name: "Jelenlegi tagság",
    codes: {
      workgroup: "munkacsoport",
      already_member: "már ennek a tartománynak a tagja",
      other_domain:
        "másik tartomány tagja; onnan előbb kézzel, átgondoltan kell kiléptetni",
      unknown: "nem állapítható meg",
    },
  },
  dns: {
    name: "DNS és tartományvezérlő",
    codes: {
      found: "elérhető",
      no_controller:
        "a gép nem talál tartományvezérlőt; ellenőrizd a DNS-beállítását (Windows-hibakód mellette)",
    },
  },
  network: {
    name: "Hálózati elérés",
    codes: {
      open: "minden szükséges port elérhető",
      closed: "a tartományvezérlő ezen portjai nem érhetők el",
    },
  },
  time: {
    name: "Óra",
    codes: {
      close: "egyezik a tartományvezérlőével (eltérés másodpercben)",
      off: "eltér a tartományvezérlőétől (másodpercben)",
      too_far:
        "5 percnél jobban eltér, ezzel a belépés nem sikerülhet (másodpercben)",
      unknown: "nem sikerült összehasonlítani",
    },
  },
  restart: {
    name: "Függő újraindítás",
    codes: { none: "nincs", pending: "a gép újraindításra vár" },
  },
  name: {
    name: "Gépnév",
    codes: {
      same: "nem változik",
      rename: "a gép új nevet kap; a mostani neve",
    },
  },
  connector: {
    name: "Connector",
    codes: {
      offline: "a connector gépe nem érhető el",
      not_enabled: "a connectoron nincs beállítva beléptető fiók",
      busy: "a connector gépén most más háttérművelet fut",
      no_answer: "a connector nem válaszolt",
    },
  },
  unit: {
    name: "Szervezeti egység",
    codes: {
      found: "megvan",
      missing: "nem található, vagy a beléptető fiók nem látja",
      bind: "a címtár elutasította a beléptető fiókot",
      connect: "a connector nem éri el a címtárat",
      tls: "a címtár tanúsítványa nem fogadható el",
      search: "a címtár nem válaszolt a keresésre",
      boundary: "kívül esik a megengedett határon",
      insecure: "a címtár címe nem titkosított",
    },
  },
  right: {
    name: "Jog a szervezeti egységben",
    codes: {
      granted: "a beléptető fiók létrehozhat itt számítógépet",
      missing: "a beléptető fiók itt nem hozhat létre számítógépet",
    },
  },
  account: {
    name: "Számítógépfiók",
    codes: {
      none: "a név szabad",
      exists:
        "ilyen nevű fiók már van itt; a Windows csak a létrehozójának vagy külön szabályzattal engedi újra használni",
      elsewhere: "ilyen nevű fiók már van a tartomány más részén",
      unknown: "nem állapítható meg",
    },
  },
};
const itemsEn: Items = {
  device: {
    name: "Target device",
    codes: {
      offline: "the device is not reachable",
      not_enabled: "joining a domain is not allowed on the device",
      busy: "another background operation runs on the device now",
      no_answer: "the device did not answer",
    },
  },
  edition: {
    name: "Windows edition",
    codes: { fits: "can be joined", home: "this edition cannot join a domain" },
  },
  membership: {
    name: "Current membership",
    codes: {
      workgroup: "workgroup",
      already_member: "already a member of this domain",
      other_domain:
        "member of another domain; it has to leave that one first, by hand and on purpose",
      unknown: "cannot be told",
    },
  },
  dns: {
    name: "DNS and domain controller",
    codes: {
      found: "reachable",
      no_controller:
        "the device finds no domain controller; check its DNS settings (Windows error beside it)",
    },
  },
  network: {
    name: "Network",
    codes: {
      open: "every port needed is reachable",
      closed: "these ports of the domain controller are not reachable",
    },
  },
  time: {
    name: "Clock",
    codes: {
      close: "agrees with the domain controller (difference in seconds)",
      off: "differs from the domain controller (in seconds)",
      too_far:
        "differs by more than 5 minutes, so joining cannot succeed (in seconds)",
      unknown: "could not be compared",
    },
  },
  restart: {
    name: "Pending restart",
    codes: { none: "none", pending: "the device waits for a restart" },
  },
  name: {
    name: "Computer name",
    codes: {
      same: "does not change",
      rename: "the device gets a new name; its present one is",
    },
  },
  connector: {
    name: "Connector",
    codes: {
      offline: "the connector's device is not reachable",
      not_enabled: "the connector has no account for joining",
      busy: "another background operation runs on the connector now",
      no_answer: "the connector did not answer",
    },
  },
  unit: {
    name: "Organizational unit",
    codes: {
      found: "found",
      missing: "not found, or the joining account does not see it",
      bind: "the directory refused the joining account",
      connect: "the connector does not reach the directory",
      tls: "the directory's certificate is not accepted",
      search: "the directory did not answer the search",
      boundary: "outside the allowed boundary",
      insecure: "the directory's address is not encrypted",
    },
  },
  right: {
    name: "Right in the unit",
    codes: {
      granted: "the joining account may create computers here",
      missing: "the joining account may not create computers here",
    },
  },
  account: {
    name: "Computer account",
    codes: {
      none: "the name is free",
      exists:
        "an account of this name is already here; Windows lets only its creator, or a special policy, reuse it",
      elsewhere: "an account of this name is elsewhere in the domain",
      unknown: "cannot be told",
    },
  },
};

const hu = {
  title: "Tartományba léptetés",
  hint: "Előbb ellenőrizzük a célgépet és a címtárat. Az ellenőrzés semmit nem változtat meg, sem a gépen, sem a címtárban.",
  noConnector:
    "Ennél az ügyfélnél nincs kijelölt címtár-connector, ezért nincs tartomány, amelybe a gép beléptethető. A connector a Felderítés és regisztráció nézetben jelölhető ki.",
  targetOff:
    "Ezen a gépen a tartományba léptetés nincs engedélyezve. A gép rendszergazdája az agent beállításában engedélyezheti.",
  connectorOff:
    "A connectoron nincs beállítva beléptető fiók. Ez a fiók a connector gépén van, a szerverre nem kerül.",
  customer: "Ügyfél",
  device: "Eszköz",
  domain: "Tartomány",
  connector: "Connector",
  unit: "Szervezeti egység (OU)",
  loadUnits: "OU-k betöltése",
  unitHint: "Csak a connector határán belüli OU választható.",
  truncated: "A lista nem teljes; más OU neve beírható.",
  name: "Gépnév a tartományban",
  check: "Ellenőrzés",
  checking: "Ellenőrzés folyamatban…",
  result: "Legutóbbi ellenőrzés",
  ready: "A gép beléptethető",
  notReady: "A gép most nem léptethető be",
  at: (when: string, who: string | null) => (who ? `${when} · ${who}` : when),
  states: { ok: "rendben", warning: "figyelmeztetés", failed: "akadály" },
  items: itemsHu,
  unitsFailed: "A connector nem tudta felsorolni az OU-kat.",
  start: "Beléptetés előkészítése",
  startHint:
    "A connector létrehozza a számítógépfiókot a címtárban, a gép pedig átveszi a beléptetéshez szükséges, titkosított csomagot. A tartománytagság a gép következő újraindításakor lép életbe.",
  noCreate:
    "Ez a connector csak ellenőrizni tud. Számítógépfiókot Windows-gépen futó connector hozhat létre.",
  old: "Az ellenőrzés 15 percnél régebbi. A beléptetéshez futtasd le újra.",
  reuse:
    "A már meglévő, azonos nevű számítógépfiók újrahasználata. Ha egy másik gép használja, az elveszíti a tartományi kapcsolatát.",
  confirmTitle: "Gép beléptetése a tartományba",
  confirmText: (device: string, name: string, unit: string) =>
    `${device} a következő újraindításkor ${name} néven a tartomány tagja lesz, itt: ${unit}. A művelet létrehoz egy számítógépfiókot a címtárban; ezt a MIDAS nem törli.`,
  confirm: "Előkészítés",
  joinTitle: "Legutóbbi beléptetés",
  restart: "Újraindítás tervezése",
  restartHint:
    "Az újraindítást te hagyod jóvá, a gép karbantartási ablaka és a bejelentkezett felhasználó figyelmeztetése szerint. Utána a gép magától jelenti, hogy tag lett-e; ezt nem kell külön kérni.",
  returned:
    "A gép újraindult és a tartomány tagja, de a tartományvezérlő még nem fogadta el a fiókját. Fél óráig percenként újra megkérdezzük.",
  withdraw: "Csomag visszavonása",
  keptUntil: "A csomag eddig várja a gépet",
  leftover:
    "A címtárban maradhatott egy számítógépfiók; ezt a címtárban kell ellenőrizni és rendezni.",
  statuses: {
    requested: "A gép kulcsának kérése",
    provisioning: "Számítógépfiók létrehozása a címtárban",
    provisioned: "A titkosított csomag a gépre vár",
    delivered: "A gép megkapta a csomagot, a válaszára várunk",
    applied: "Előkészítve: a tagság a következő újraindításkor lép életbe",
    uncertain:
      "Bizonytalan: a művelet a célgépen megszakadt. A következő újraindítás után a gép megmondja, tag lett-e",
    joined: "A gép a tartomány igazolt tagja",
    failed: "Nem sikerült",
    expired: "Lejárt: a gép egy órán belül nem vette át a csomagot",
    cancelled: "Visszavonva",
  } as Record<string, string>,
  reasons: {
    offline: "a célgép nem érhető el",
    not_enabled: "a célgépen nincs engedélyezve",
    busy: "a célgépen más háttérművelet fut",
    no_answer: "a célgép nem válaszolt",
    connector:
      "a connector nem érhető el, foglalt, vagy nem hozhat létre fiókot",
    denied: "a kérő kezelőnek már nincs joga hozzá",
    server: "a kiszolgáló újraindult, mielőtt elkezdődött volna",
    refused: "az agent elutasította az engedélyt",
    directory: "a címtár elutasította",
    device: "a célgép Windowsa elutasította",
    unknown: "megszakadt, miközben a fiók készült; az eredménye nem ismert",
    interrupted: "a célgépen megszakadt; az eredménye nem ismert",
    not_member: "az újraindítás után a gép nem lett tag",
    other_domain: "a gép másik tartomány tagja",
    other_name: "a gép tag lett, de nem a kért néven",
    trust: "a tartomány nem fogadta el a gép fiókját",
    unreadable: "a csomagot nem lehetett megnyitni",
    key_lost:
      "a célgép agentje közben újraindult, ezért a csomag már nem nyitható meg",
    operator: "a kezelő vonta vissza",
    halted: "vészleállítás miatt visszavonva",
    restored: "a szerver visszaállításakor visszavonva",
  } as Record<string, string>,
  errors: {
    5: "a beléptető fióknak nincs hozzá joga",
    1311: "a tartományvezérlő most nem érhető el a gépről",
    1326: "hibás a beléptető fiók neve vagy jelszava",
    1355: "a tartomány nem érhető el a connectorról",
    2224: "ilyen nevű fiók már van",
    2691: "a gép már tartomány tagja",
    2732: "a Windows biztonsági szabálya nem engedi a meglévő fiók újrahasználatát",
    8557: "a fiók elérte a létrehozható számítógépek számát",
  } as Record<number, string>,
  errorCode: (code: number) => `Windows-hibakód: ${code}`,
  setTitle: "Connector beállítása",
  set: "Connector kijelölése",
  change: "Módosítás",
  setHint:
    "A kijelölt gép az ügyfél hálózatában, titkosított kapcsolaton olvassa a címtárat. A hozzá tartozó fiókok a gépen vannak, ide nem kell megadni őket.",
  url: "A címtár címe",
  ca: "A címtár CA-tanúsítványa (PEM)",
  bases: "Megengedett OU-k, soronként egy",
  save: "Mentés",
  saving: "Mentés…",
  cancel: "Mégse",
  saved: "A connector beállítása elkészült.",
};
const en: typeof hu = {
  title: "Join domain",
  hint: "The device and the directory are checked first. The check changes nothing, neither on the device nor in the directory.",
  noConnector:
    "This customer has no designated directory connector, so there is no domain to join. The connector is designated in the Discovery and enrollment view.",
  targetOff:
    "Joining a domain is not allowed on this device. The device's administrator can allow it in the agent's configuration.",
  connectorOff:
    "The connector has no account for joining. That account is on the connector's device and never reaches the server.",
  customer: "Customer",
  device: "Device",
  domain: "Domain",
  connector: "Connector",
  unit: "Organizational unit (OU)",
  loadUnits: "Load OUs",
  unitHint: "Only an OU inside the connector's boundary can be chosen.",
  truncated: "The list is not complete; the name of another OU can be typed.",
  name: "Computer name in the domain",
  check: "Check",
  checking: "Checking…",
  result: "Latest check",
  ready: "The device can be joined",
  notReady: "The device cannot be joined now",
  at: (when, who) => (who ? `${when} · ${who}` : when),
  states: { ok: "fine", warning: "warning", failed: "obstacle" },
  items: itemsEn,
  unitsFailed: "The connector could not list the OUs.",
  start: "Prepare joining",
  startHint:
    "The connector creates the computer account in the directory, and the device takes the encrypted package it needs to join. The membership takes effect at the device's next restart.",
  noCreate:
    "This connector can only check. A connector on a Windows device can create computer accounts.",
  old: "The check is older than 15 minutes. Run it again before joining.",
  reuse:
    "Reuse the computer account of this name that already exists. If another device uses it, that one loses its connection to the domain.",
  confirmTitle: "Join a device to the domain",
  confirmText: (device, name, unit) =>
    `At its next restart ${device} becomes a member of the domain as ${name}, in ${unit}. This creates a computer account in the directory, which MIDAS does not delete.`,
  confirm: "Prepare",
  joinTitle: "Latest join",
  restart: "Plan a restart",
  restartHint:
    "You approve the restart, within the device's maintenance window and with a warning to whoever is signed in. Afterwards the device reports by itself whether it has become a member; that needs no request.",
  returned:
    "The device has restarted and is a member of the domain, but the domain controller has not accepted its account yet. It is asked again every minute for half an hour.",
  withdraw: "Withdraw the package",
  keptUntil: "The package waits for the device until",
  leftover:
    "A computer account may have been left in the directory; it has to be checked and settled there.",
  statuses: {
    requested: "Asking the device for its key",
    provisioning: "Creating the computer account in the directory",
    provisioned: "The encrypted package waits for the device",
    delivered: "The device has the package; waiting for its answer",
    applied: "Prepared: the membership takes effect at the next restart",
    uncertain:
      "Uncertain: it broke on the target device. After the next restart the device tells whether it has become a member",
    joined: "The device is a confirmed member of the domain",
    failed: "Did not succeed",
    expired: "Expired: the device did not take the package within an hour",
    cancelled: "Withdrawn",
  },
  reasons: {
    offline: "the target device is not reachable",
    not_enabled: "it is not allowed on the target device",
    busy: "another background operation runs on the target device",
    no_answer: "the target device did not answer",
    connector:
      "the connector is not reachable, is busy, or may not create accounts",
    denied: "the operator who asked no longer has the right",
    server: "the server restarted before it began",
    refused: "the agent refused the grant",
    directory: "the directory refused",
    device: "Windows on the target device refused",
    unknown:
      "it broke while the account was being created; the result is unknown",
    interrupted: "it broke on the target device; the result is unknown",
    not_member: "the device did not become a member after the restart",
    other_domain: "the device is a member of another domain",
    other_name: "the device became a member, but not under the requested name",
    trust: "the domain did not accept the device's account",
    unreadable: "the package could not be opened",
    key_lost:
      "the target's agent restarted meanwhile, so the package can no longer be opened",
    operator: "an operator withdrew it",
    halted: "withdrawn by an emergency stop",
    restored: "withdrawn when the server was restored",
  },
  errors: {
    5: "the joining account has no right to it",
    1311: "the domain controller cannot be reached from the device now",
    1326: "the joining account's name or password is wrong",
    1355: "the domain is not reachable from the connector",
    2224: "an account of this name already exists",
    2691: "the device is already a member of a domain",
    2732: "a Windows security policy does not allow reusing the existing account",
    8557: "the account has reached the number of computers it may create",
  },
  errorCode: (code) => `Windows error: ${code}`,
  setTitle: "Connector settings",
  set: "Designate a connector",
  change: "Change",
  setHint:
    "The designated device reads the directory inside the customer's network over an encrypted connection. Its accounts are on the device and are not entered here.",
  url: "Address of the directory",
  ca: "CA certificate of the directory (PEM)",
  bases: "Allowed OUs, one per line",
  save: "Save",
  saving: "Saving…",
  cancel: "Cancel",
  saved: "The connector has been set.",
};
export const domainCopy: Record<Language, typeof hu> = { hu, en };
