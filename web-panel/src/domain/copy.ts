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
