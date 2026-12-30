import type { RunSummary, ScriptLanguage } from "./model";

export const languageNames: Record<ScriptLanguage, string> = {
  powershell51: "Windows PowerShell 5.1",
  powershell7: "PowerShell 7",
  cmd: "cmd",
  bash: "bash",
};

const hu = {
  library: "Szkriptkönyvtár",
  libraryHint:
    "Az elmentett verzió nem módosítható; minden szerkesztés új verziót készít.",
  empty: "Még nincs szkript a könyvtárban.",
  create: "Új szkript",
  edit: "Szerkesztés",
  archived: "Archivált",
  showArchived: "Archiváltak mutatása",
  archive: "Archiválás",
  restore: "Visszaállítás",
  version: (number: number) => `${number}. verzió`,
  updated: "Módosítva",
  name: "Név",
  description: "Leírás",
  language: "Nyelv",
  body: "Szkript",
  bodyHint:
    "A paraméterek környezeti változóként érkeznek, például MIDAS_PARAM_Mappa. Jelszót ne írj a szkriptbe.",
  timeout: "Időkorlát (másodperc)",
  note: "Megjegyzés a verzióhoz",
  parameters: "Paraméterek",
  addParameter: "Paraméter hozzáadása",
  removeParameter: (name: string) => `${name || "Paraméter"} eltávolítása`,
  parameterName: "Paraméter neve",
  parameterLabel: "Megjelenő név",
  parameterDefault: "Alapérték",
  required: "Kötelező",
  secret: "Titkos",
  secretHint: "Titkos paraméter értékét a rendszer nem tárolja.",
  save: "Mentés",
  saveVersion: "Mentés új verzióként",
  saving: "Mentés…",
  cancel: "Mégse",
  saved: "Mentve.",
  history: "Verziók",
  shown: "Betöltve",
  load: (number: number) => `A(z) ${number}. verzió betöltése`,
  problems: {
    name: "Adj meg legfeljebb 120 karakteres nevet.",
    body: "A szkript nem lehet üres, és legfeljebb 64 KiB lehet.",
    parameters:
      "A paraméternevek betűvel kezdődjenek, csak ékezet nélküli betűt, számot és aláhúzást tartalmazzanak, és ne ismétlődjenek.",
    timeout: "Az időkorlát 1 és 3600 másodperc között lehet.",
  },
  conflict:
    "A nevet már másik szkript használja, vagy közben új verzió készült. A szerkesztett szöveg megmaradt; töltsd be a legújabb verziót, és hasonlítsd össze.",
  title: "Szkriptek futtatása",
  off: "Ezen a gépen nincs bekapcsolva a szkriptfuttatás. A gép rendszergazdája az agent „scripts” beállításával kapcsolhatja be.",
  offline: "A gép most nem érhető el, szkript nem indítható rajta.",
  none: "Nincs ezen a gépen futtatható szkript a könyvtárban.",
  choose: "Szkript",
  target: (device: string) => `Célgép: ${device}`,
  account:
    "A szkript az agent szolgáltatásfiókjával fut; Windowson ez teljes rendszerjog.",
  optional: "nem kötelező",
  byDefault: (value: string) => `alapérték: ${value}`,
  missing: (names: string) => `Hiányzó érték: ${names}.`,
  run: "Futtatás",
  starting: "Indítás…",
  busy: "A gépen már fut egy szkript. Várd meg a végét, vagy állítsd le.",
  confirm:
    "A futtatáshoz friss passkey-megerősítés kell. Erősítsd meg, majd indítsd el újra.",
  recent: "Korábbi futások",
  noRuns: "Ezen a gépen még nem futott szkript.",
  details: "Részletek",
  stop: "Leállítás",
  stopping: "Leállítás kérve…",
  output: "Kimenet",
  errors: "Hibakimenet",
  noOutput: "Nincs kimenet.",
  outputRemoved: "A kimenetet a megőrzési idő letelte után a szerver törölte.",
  truncated: "A kimenet elérte az 1 MiB-os határt, a többi elveszett.",
  startedBy: "Indította",
  ranAs: "Fiók",
  started: "Indítás",
  hidden: "titkos",
  close: "Bezárás",
  waits: {
    offline: "a gép nem érhető el",
    busy: "a gépen másik szkript fut",
    support: "távsegítés zajlik a gépen",
    halted: "vészleállítás van érvényben",
    window: "a karbantartási ablakra",
    window_short: "a szkript időkorlátja hosszabb a karbantartási ablaknál",
    no_window: "a szervernek nincs karbantartási ablaka",
  } as Record<string, string>,
  forAlert: "riasztásra indult",
  jobs: "Ütemezett szkriptek",
  jobsHint:
    "A futás megvárja, amíg a gép elérhető és szabad. Ha a megadott ideig nem az, lejár.",
  newJob: "Új ütemezés",
  noJobs: "Nincs ütemezett szkript.",
  jobSaved: "Az ütemezés elkészült.",
  jobCancelled: "Az ütemezés leállítva. A már futó szkript tovább fut.",
  jobStopped: "Leállítva",
  jobDone: "Befejeződött",
  jobOpen: "Folyamatban",
  cancelJob: "Ütemezés leállítása",
  next: "Következő",
  notDue: "még nem esedékes",
  repeat: { once: "Egyszer", day: "Naponta", week: "Hetente" },
  repeats: "Ismétlés",
  startsAt: "Kezdés",
  startHint:
    "Kezdés nélkül azonnal esedékes. Az ismétlés a helyi időt tartja, óraátállításkor is.",
  waitsFor: "Várakozás a gépre legfeljebb",
  duration: (seconds: number) =>
    seconds < 86_400 ? `${seconds / 3600} óra` : `${seconds / 86_400} nap`,
  devices: (count: number) => `Gépek (${count} kiválasztva)`,
  noDevices:
    "Nincs olyan gép, amelyen ez a szkript futhat. A gépen be kell kapcsolni a szkriptfuttatást.",
  noDevice: "Válassz legalább egy gépet.",
  past: "A kezdés nem lehet múltbeli.",
  pickAll: "Mind kiválasztása",
  pickNone: "Kiválasztás törlése",
  secretJob:
    "Ez a szkript titkos paramétert kér. A titkokat nem tároljuk, ezért csak azonnal, a gép oldaláról futtatható.",
  schedule: "Ütemezés",
  withdraw: "Visszavonás",
  due: "Esedékes",
  expires: "Lejár",
  jobStatus: {
    waiting: "várakozik",
    pending: "előkészítés",
    running: "fut",
    exited: "lefutott",
    timed_out: "túllépte az időkorlátot",
    cancelled: "leállítva",
    refused: "nem indult el",
    lost: "megszakadt",
    expired: "lejárt",
  },
  status: (
    run: Pick<RunSummary, "status" | "reason" | "exit_code">,
  ): string => {
    switch (run.status) {
      case "waiting":
        return `Várakozik: ${hu.waits[run.reason ?? ""] ?? "a gépre"}`;
      case "expired":
        return `Lejárt, mert várakozott: ${hu.waits[run.reason ?? ""] ?? "a gépre"}`;
      case "pending":
        return "Előkészítés";
      case "running":
        return "Fut";
      case "exited":
        return run.exit_code === 0
          ? "Sikeresen lefutott"
          : `Hibával ért véget (kód: ${run.exit_code ?? "ismeretlen"})`;
      case "timed_out":
        return "Túllépte az időkorlátot, leállítva";
      case "cancelled":
        return run.reason === "connection"
          ? "Leállt, mert megszakadt a kapcsolat"
          : run.reason === "resolved"
            ? "Visszavonva indulás előtt, mert már nem volt rá szükség"
            : run.reason === "restored"
              ? "Visszavonva a szerver visszaállításakor; azóta lefuthatott"
              : "Leállítva";
      case "lost":
        return run.reason === "interrupted"
          ? "Elindult, de megszakadt; az eredmény nem ismert"
          : "Megszakadt a kapcsolat; az eredményt a gép visszatérésekor egyeztetjük";
      case "refused":
        return (
          {
            interpreter: "Nem indult: a gépen nincs ilyen értelmező",
            expired: "Nem indult: az engedély lejárt",
            busy: "Nem indult: a gépen már fut szkript",
            fresh_passkey_required: "Nem indult: elavult a passkey-megerősítés",
            denied: "Nem indult: megszűnt a jogosultság",
            no_answer: "Nem indult: az agent nem válaszolt",
            connection: "Nem indult: megszakadt a kapcsolat",
            archived: "Nem indult: a szkriptet archiválták",
          }[run.reason ?? ""] ?? "Nem indult el"
        );
    }
  },
};

const en: {
  [Key in keyof typeof hu]: (typeof hu)[Key] extends string
    ? string
    : (typeof hu)[Key];
} = {
  library: "Script library",
  libraryHint: "A saved version never changes; every edit makes a new version.",
  empty: "The library has no scripts yet.",
  create: "New script",
  edit: "Edit",
  archived: "Archived",
  showArchived: "Show archived",
  archive: "Archive",
  restore: "Restore",
  version: (number) => `Version ${number}`,
  updated: "Changed",
  name: "Name",
  description: "Description",
  language: "Language",
  body: "Script",
  bodyHint:
    "Parameters arrive as environment variables, for example MIDAS_PARAM_Folder. Do not write passwords into the script.",
  timeout: "Time limit (seconds)",
  note: "Note on this version",
  parameters: "Parameters",
  addParameter: "Add parameter",
  removeParameter: (name) => `Remove ${name || "parameter"}`,
  parameterName: "Parameter name",
  parameterLabel: "Shown name",
  parameterDefault: "Default",
  required: "Required",
  secret: "Secret",
  secretHint: "The value of a secret parameter is never stored.",
  save: "Save",
  saveVersion: "Save as new version",
  saving: "Saving…",
  cancel: "Cancel",
  saved: "Saved.",
  history: "Versions",
  shown: "Loaded",
  load: (number) => `Load version ${number}`,
  problems: {
    name: "Enter a name of at most 120 characters.",
    body: "The script must not be empty and may be at most 64 KiB.",
    parameters:
      "Parameter names start with a letter, contain only unaccented letters, digits and underscores, and must differ.",
    timeout: "The time limit must be between 1 and 3600 seconds.",
  },
  conflict:
    "Another script already has this name, or a new version was saved meanwhile. Your edited text is kept; load the latest version and compare.",
  title: "Run scripts",
  off: 'Running scripts is not turned on for this device. An administrator of the device turns it on with the agent\'s "scripts" setting.',
  offline: "The device is not reachable now, so no script can start on it.",
  none: "The library has no script that runs on this device.",
  choose: "Script",
  target: (device) => `Device: ${device}`,
  account:
    "The script runs as the agent's service account; on Windows that means full system rights.",
  optional: "optional",
  byDefault: (value) => `default: ${value}`,
  missing: (names) => `Missing value: ${names}.`,
  run: "Run",
  starting: "Starting…",
  busy: "A script is already running on this device. Wait for it to end, or stop it.",
  confirm:
    "Running a script needs a fresh passkey confirmation. Confirm, then start it again.",
  recent: "Earlier runs",
  noRuns: "No script has run on this device yet.",
  details: "Details",
  stop: "Stop",
  stopping: "Stop requested…",
  output: "Output",
  errors: "Error output",
  noOutput: "No output.",
  outputRemoved:
    "The server deleted the output when its retention time was over.",
  truncated: "The output reached the 1 MiB limit; the rest is lost.",
  startedBy: "Started by",
  ranAs: "Account",
  started: "Started",
  hidden: "secret",
  close: "Close",
  waits: {
    offline: "the device is not reachable",
    busy: "another script runs on the device",
    support: "remote support is in progress on the device",
    halted: "an emergency stop is in force",
    window: "for the maintenance window",
    window_short:
      "the script's time limit is longer than the maintenance window",
    no_window: "the server has no maintenance window",
  },
  forAlert: "started for an alert",
  jobs: "Scheduled scripts",
  jobsHint:
    "A run waits until the device is reachable and free. If that does not happen in the given time, it expires.",
  newJob: "New schedule",
  noJobs: "No scripts are scheduled.",
  jobSaved: "The script is scheduled.",
  jobCancelled:
    "The schedule is stopped. A script that is already running continues.",
  jobStopped: "Stopped",
  jobDone: "Finished",
  jobOpen: "In progress",
  cancelJob: "Stop schedule",
  next: "Next",
  notDue: "not due yet",
  repeat: { once: "Once", day: "Daily", week: "Weekly" },
  repeats: "Repeat",
  startsAt: "Start",
  startHint:
    "Without a start it is due at once. Repetition keeps the local time, also when the clocks change.",
  waitsFor: "Wait for the device at most",
  duration: (seconds) =>
    seconds < 86_400
      ? `${seconds / 3600} ${seconds === 3600 ? "hour" : "hours"}`
      : `${seconds / 86_400} ${seconds === 86_400 ? "day" : "days"}`,
  devices: (count) => `Devices (${count} selected)`,
  noDevices:
    "No device can run this script. Running scripts has to be turned on for the device.",
  noDevice: "Select at least one device.",
  past: "The start cannot be in the past.",
  pickAll: "Select all",
  pickNone: "Clear selection",
  secretJob:
    "This script needs a secret parameter. Secrets are not stored, so it only runs at once, from the device's page.",
  schedule: "Schedule",
  withdraw: "Withdraw",
  due: "Due",
  expires: "Expires",
  jobStatus: {
    waiting: "waiting",
    pending: "preparing",
    running: "running",
    exited: "finished",
    timed_out: "exceeded the time limit",
    cancelled: "stopped",
    refused: "did not start",
    lost: "interrupted",
    expired: "expired",
  },
  status: (run) => {
    switch (run.status) {
      case "waiting":
        return `Waiting: ${en.waits[run.reason ?? ""] ?? "for the device"}`;
      case "expired":
        return `Expired while waiting: ${en.waits[run.reason ?? ""] ?? "for the device"}`;
      case "pending":
        return "Preparing";
      case "running":
        return "Running";
      case "exited":
        return run.exit_code === 0
          ? "Finished successfully"
          : `Ended with an error (code ${run.exit_code ?? "unknown"})`;
      case "timed_out":
        return "Exceeded the time limit and was stopped";
      case "cancelled":
        return run.reason === "connection"
          ? "Stopped because the connection broke"
          : run.reason === "resolved"
            ? "Withdrawn before it started, because it was no longer needed"
            : run.reason === "restored"
              ? "Withdrawn when the server was restored; it may have run since"
              : "Stopped";
      case "lost":
        return run.reason === "interrupted"
          ? "Started but was interrupted; the result is unknown"
          : "The connection broke; the result is checked when the device returns";
      case "refused":
        return (
          {
            interpreter: "Did not start: the device has no such interpreter",
            expired: "Did not start: the grant expired",
            busy: "Did not start: a script is already running",
            fresh_passkey_required:
              "Did not start: the passkey confirmation went stale",
            denied: "Did not start: the permission is gone",
            no_answer: "Did not start: the agent did not answer",
            connection: "Did not start: the connection broke",
            archived: "Did not start: the script was archived",
          }[run.reason ?? ""] ?? "Did not start"
        );
    }
  },
};

export const scriptCopy = { hu, en };
