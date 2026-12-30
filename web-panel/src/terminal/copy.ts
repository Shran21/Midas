import type { Language } from "../i18n";

const reasons = {
  hu: {
    closed: "A terminál bezárva.",
    idle: "A terminál bezárult, mert fél órája nem írt bele senki.",
    timed_out: "A terminál bezárult, mert elérte a nyolcórás időkorlátot.",
    connection: "Megszakadt a kapcsolat a géppel; a futó program is leállt.",
    offline: "A gép nem érhető el, vagy ki van kapcsolva rajta a terminál.",
    halted: "Vészleállítás van érvényben; terminál nem nyitható.",
    busy: "A gépen már nyitva van egy terminál.",
    denied: "Nincs jogod terminált nyitni ezen a gépen.",
    signed_out: "A terminál bezárult, mert megszűnt a bejelentkezésed.",
    stopped: "A terminált egy kezelő leállította.",
    changed: "Közben megváltozott, hogy mi nyitható meg a gépen. Próbáld újra.",
    fresh_passkey_required:
      "Erősítsd meg a személyazonosságodat, és próbáld újra.",
    nothing_to_open: "A gépen nincs megnyitható parancssor.",
    no_answer: "A gép nem válaszolt.",
    failed: "A parancssor nem indult el a gépen.",
    server: "A kiszolgáló újraindult.",
  } as Record<string, string>,
  en: {
    closed: "The terminal is closed.",
    idle: "The terminal closed because nobody typed for half an hour.",
    timed_out: "The terminal closed at its eight-hour limit.",
    connection:
      "The connection to the device broke; the running program was ended too.",
    offline: "The device is not reachable, or its terminal is turned off.",
    halted: "An emergency stop is in force; no terminal can be opened.",
    busy: "A terminal is already open on the device.",
    denied: "You may not open a terminal on this device.",
    signed_out: "The terminal closed because you are no longer signed in.",
    stopped: "An operator stopped the terminal.",
    changed: "What can be opened on the device has changed. Try again.",
    fresh_passkey_required: "Confirm your identity and try again.",
    nothing_to_open: "The device has no shell to open.",
    no_answer: "The device did not answer.",
    failed: "The shell did not start on the device.",
    server: "The server restarted.",
  } as Record<string, string>,
};

const hu = {
  title: "Terminál",
  hint: "Parancssor a gépen, bejelentkezett felhasználó nélkül is. A megnyitás, a fiók és a lezárás bekerül a naplóba, a beírt és kiírt szöveg nem. Az oldal elhagyása bezárja a terminált, és leállítja, ami benne fut.",
  off: "Ezen a gépen a terminál nincs bekapcsolva. A gép rendszergazdája az agent beállításában kapcsolhatja be.",
  offline: "A gép most nem érhető el.",
  connect: "Terminál megnyitása",
  connecting: "Kapcsolódás…",
  shell: "Parancssor",
  account: "Fiók",
  shells: {
    powershell7: "PowerShell 7",
    powershell51: "Windows PowerShell 5.1",
    cmd: "Parancssor (cmd)",
    bash: "Bash",
  } as Record<string, string>,
  runAs: {
    service: (name: string) => `Az agent fiókja (${name})`,
    user: (name: string) => `Bejelentkezett felhasználó (${name})`,
    root: (name: string) => `Teljes rendszergazda (${name})`,
  } as Record<string, (name: string) => string>,
  power:
    "Ennek a fióknak teljes joga van a gépen. A parancsok azonnal végrehajtódnak.",
  open: "Megnyitás",
  cancel: "Mégse",
  close: "Bezárás",
  leave: "A Shift+F6 kilép a terminálból a billentyűzettel.",
  reader: "Képernyőolvasó-mód: a kiírt szöveg felolvasható",
  screen: (shell: string, name: string) => `${shell}, ${name}`,
  exited: (code: number | null) =>
    code === null
      ? "A parancssor kilépett."
      : `A parancssor kilépett (kód: ${code}).`,
  ended: (reason: string) => reasons.hu[reason] ?? "A terminál bezárult.",
  history: "Legutóbbi terminálok",
  empty: "Ezen a gépen még nem nyitottak terminált.",
  openNow: "nyitva",
  stop: "Leállítás",
  stopped: "A terminál leállítását kértük.",
};

const en: typeof hu = {
  title: "Terminal",
  hint: "A command line on the device, also with nobody signed in. Opening it, the account and its end are recorded; what is typed and printed is not. Leaving this page closes the terminal and ends what runs in it.",
  off: "The terminal is not turned on for this device. The device's administrator can turn it on in the agent's configuration.",
  offline: "The device is not reachable now.",
  connect: "Open a terminal",
  connecting: "Connecting…",
  shell: "Shell",
  account: "Account",
  shells: {
    powershell7: "PowerShell 7",
    powershell51: "Windows PowerShell 5.1",
    cmd: "Command Prompt (cmd)",
    bash: "Bash",
  },
  runAs: {
    service: (name) => `The agent's account (${name})`,
    user: (name) => `Signed-in user (${name})`,
    root: (name) => `Full administrator (${name})`,
  },
  power:
    "This account has every right on the device. Commands take effect at once.",
  open: "Open",
  cancel: "Cancel",
  close: "Close",
  leave: "Shift+F6 leaves the terminal with the keyboard.",
  reader: "Screen reader mode: printed text can be read aloud",
  screen: (shell, name) => `${shell}, ${name}`,
  exited: (code) =>
    code === null ? "The shell exited." : `The shell exited (code ${code}).`,
  ended: (reason) => reasons.en[reason] ?? "The terminal closed.",
  history: "Latest terminals",
  empty: "No terminal has been opened on this device yet.",
  openNow: "open",
  stop: "Stop",
  stopped: "The terminal was asked to stop.",
};

export const terminalCopy: Record<Language, typeof hu> = { hu, en };
