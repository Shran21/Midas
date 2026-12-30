import type { PatchRun } from "./model";

type State = Pick<PatchRun, "status" | "reason">;

const hu = {
  title: "Frissítések",
  kind: {
    windows: "Windows",
    machine: "gépszintű alkalmazás",
    user: "a felhasználó alkalmazása",
    linux: "Linux-csomag",
    package: "telepítőcsomag",
  },
  source: {
    windows: "Windows-frissítések",
    machine: "Gépszintű alkalmazások (WinGet)",
    user: "A bejelentkezett felhasználó alkalmazásai (WinGet)",
    linux: "Linux-csomagok (apt vagy dnf)",
    package: "Telepítőcsomagok",
  },
  access: {
    failed: "a keresés nem sikerült",
    no_powershell7: "nem elérhető, a gépen nincs PowerShell 7",
    no_module: "nem elérhető, hiányzik a WinGet PowerShell-modulja",
    no_winget: "nem elérhető, a WinGet nincs telepítve",
    unsupported_windows: "nem elérhető ezen a Windows-kiadáson",
    policy: "csoportházirend tiltja",
    no_user: "nincs bejelentkezett felhasználó",
    no_helper: "nem elérhető, a frissítő segédszolgáltatás nem fut",
  } as Record<string, string>,
  route:
    "Ahol a WinGet nem érhető el, ott az alkalmazás ezen az úton nem frissíthető.",
  onDevices: (count: number) => `${count} gépen`,
  installedNow: (version: string) => `most: ${version}`,
  hint: "A jóváhagyott frissítés a gép karbantartási ablakában települ. Kezdd egy próbacsoporttal, és csak utána hagyd jóvá mindenkinek. A jóváhagyás egy pontos verzióra szól.",
  handled: (count: number) => `${count} gép kezeli innen a frissítéseit.`,
  none: "Egyik gép sem jelentett hiányzó frissítést.",
  noDevices:
    "Még egyik gépen sincs bekapcsolva a frissítéskezelés. A gép rendszergazdája az agent „updates” (Windows) és „applications” (alkalmazások) beállításával kapcsolhatja be.",
  missingOn: (count: number) => `${count} gépen hiányzik`,
  severity: {
    critical: "kritikus",
    security: "biztonsági",
    important: "fontos",
    moderate: "közepes",
    low: "alacsony",
  } as Record<string, string>,
  restart: {
    unknown: "",
    never: "nem kér újraindítást",
    possible: "újraindítást kérhet",
    always: "újraindítást kér",
  },
  terms:
    "Licencfeltételét valakinek a gépen el kell fogadnia, ezért innen nem települ.",
  interactive: "Telepítés közben kérdezhet, ezért innen nem települ.",
  approve: "Jóváhagyás",
  approvePackages: (count: number) =>
    `Az összes nyitott Linux-csomag jóváhagyása (${count})`,
  packagesHint:
    "A Linux-csomagok egymásra épülhetnek. Ha egy frissítéshez másik, nem jóváhagyott csomag is kellene, egyik sem települ.",
  approveFor: "Kinek",
  everyone: "A teljes ügyfélnek",
  group: (name: string) => `Csoport: ${name}`,
  mayRestart:
    "A munkaállomások figyelmeztetés után újraindulhatnak a befejezéshez",
  serverHint:
    "Szerver magától nem indul újra; azt az eszközoldalán kell kérni.",
  save: "Jóváhagyom",
  saving: "Mentés…",
  cancel: "Mégse",
  approved: "Jóváhagyva.",
  approvedBy: (name: string, time: string) => `${name}, ${time}`,
  withRestart: "újraindítással",
  withdraw: "Jóváhagyás visszavonása",
  withdrawn:
    "A jóváhagyás visszavonva. A már megkezdett telepítés nem szakad meg.",
  past: "Korábbi jóváhagyások",
  device: "Frissítések",
  off: "Ezen a gépen nincs bekapcsolva a frissítéskezelés. A gép rendszergazdája az agent „updates” (Windows) és „applications” (alkalmazások) beállításával kapcsolhatja be.",
  searched: (time: string) => `utolsó sikeres keresés: ${time}`,
  notSearched: "Még nem érkezett keresési eredmény.",
  stale: "a lista a korábbi állapotot mutatja",
  search: "Keresés most",
  searching: "Keresés kérve. Az eredmény percekig is eltarthat.",
  current: "Nem hiányzik frissítés.",
  exitCode: (code: string) => `kilépési kód: ${code}`,
  missing: "Hiányzó frissítések",
  isApproved: "jóváhagyva",
  runs: "Telepítések",
  noRuns: "Innen még nem települt frissítés.",
  outcome: {
    installed: "telepítve",
    failed: "nem sikerült",
    not_offered: "a gépnek már nem jár",
    terms: "licencfeltétel elfogadására vár",
    interactive: "felhasználót igényel",
    restart_first: "előbb újraindítás kell",
    no_user: "nem volt bejelentkezett felhasználó",
    needs_more: "másik, nem jóváhagyott csomag is kellene hozzá",
    no_file: "a telepítőfájl nem érkezett meg épségben",
    signature: "az aláírása nem megfelelő, ezért nem futott",
    busy: "másik telepítés futott; egy óra múlva újra próbáljuk",
  } as Record<string, string>,
  status: ({ status, reason }: State): string => {
    switch (status) {
      case "waiting":
        return `Várakozik: ${
          {
            offline: "a gép nem érhető el",
            busy: "a gépen másik művelet fut",
            support: "távsegítés zajlik a gépen",
            halted: "vészleállítás van érvényben",
            window: "a karbantartási ablakra",
            window_short: "a karbantartási ablak rövidebb egy óránál",
            no_window: "a szervernek nincs karbantartási ablaka",
            denied: "a jóváhagyónak már nincs joga ehhez a géphez",
          }[reason ?? ""] ?? "a gépre"
        }`;
      case "pending":
        return "Előkészítés";
      case "installing":
        return "Települ";
      case "restart":
        return "Telepítve, újraindításra vár";
      case "verifying":
        return "Ellenőrzés új kereséssel";
      case "done":
        return "Telepítve és ellenőrizve";
      case "cancelled":
        return reason === "restored"
          ? "Visszavonva a szerver visszaállításakor"
          : "Visszavonva";
      case "refused":
        return "Az agent elutasította";
      case "failed":
        return (
          {
            still_missing: "Telepítettnek látszott, de továbbra is hiányzik",
            some_failed: "Nem minden frissítés települt",
            interrupted: "A telepítés megszakadt",
            system: "A Windows Update hibát jelzett",
            no_user:
              "Nem volt bejelentkezett felhasználó; egy óra múlva újra próbáljuk",
            unconfirmed: "Egy napon belül nem lehetett ellenőrizni",
          }[reason ?? ""] ?? "Sikertelen"
        );
    }
  },
};

const en: {
  [Key in keyof typeof hu]: (typeof hu)[Key] extends string
    ? string
    : (typeof hu)[Key];
} = {
  title: "Updates",
  kind: {
    windows: "Windows",
    machine: "machine-wide application",
    user: "the user's application",
    linux: "Linux package",
    package: "installer package",
  },
  source: {
    windows: "Windows updates",
    machine: "Machine-wide applications (WinGet)",
    user: "Applications of the signed-in user (WinGet)",
    linux: "Linux packages (apt or dnf)",
    package: "Installer packages",
  },
  access: {
    failed: "the search failed",
    no_powershell7: "not available, the device has no PowerShell 7",
    no_module: "not available, WinGet's PowerShell module is missing",
    no_winget: "not available, WinGet is not installed",
    unsupported_windows: "not available on this edition of Windows",
    policy: "blocked by group policy",
    no_user: "nobody is signed in",
    no_helper: "not available, the update helper service is not running",
  },
  route:
    "Where WinGet is not available, applications cannot be updated this way.",
  onDevices: (count) => (count === 1 ? "on 1 device" : `on ${count} devices`),
  installedNow: (version) => `now: ${version}`,
  hint: "An approved update is installed in the device's maintenance window. Start with a trial group and approve it for everyone afterwards. An approval is for one exact revision.",
  handled: (count) =>
    count === 1
      ? "1 device gets its updates from here."
      : `${count} devices get their updates from here.`,
  none: "No device reported a missing update.",
  noDevices:
    'Update management is not turned on for any device yet. An administrator of the device turns it on with the agent\'s "updates" (Windows) and "applications" settings.',
  missingOn: (count) =>
    count === 1 ? "missing on 1 device" : `missing on ${count} devices`,
  severity: {
    critical: "critical",
    security: "security",
    important: "important",
    moderate: "moderate",
    low: "low",
  },
  restart: {
    unknown: "",
    never: "needs no restart",
    possible: "may need a restart",
    always: "needs a restart",
  },
  terms:
    "Somebody has to accept its licence terms at the device, so it is not installed from here.",
  interactive:
    "It may ask questions while installing, so it is not installed from here.",
  approve: "Approve",
  approvePackages: (count) => `Approve all open Linux packages (${count})`,
  packagesHint:
    "Linux packages can depend on each other. When an update needs another package that is not approved, neither is installed.",
  approveFor: "For",
  everyone: "The whole customer",
  group: (name) => `Group: ${name}`,
  mayRestart: "Workstations may restart after a warning to finish it",
  serverHint:
    "A server never restarts by itself; request that on its device page.",
  save: "Approve",
  saving: "Saving…",
  cancel: "Cancel",
  approved: "Approved.",
  approvedBy: (name, time) => `${name}, ${time}`,
  withRestart: "with restart",
  withdraw: "Withdraw approval",
  withdrawn:
    "The approval is withdrawn. An installation that already started is not interrupted.",
  past: "Earlier approvals",
  device: "Updates",
  off: 'Update management is not turned on for this device. An administrator of the device turns it on with the agent\'s "updates" (Windows) and "applications" settings.',
  searched: (time) => `last successful search: ${time}`,
  notSearched: "No search result has arrived yet.",
  stale: "the list shows the earlier state",
  search: "Search now",
  searching: "Search requested. The result may take minutes.",
  current: "No update is missing.",
  exitCode: (code) => `exit code: ${code}`,
  missing: "Missing updates",
  isApproved: "approved",
  runs: "Installations",
  noRuns: "No update was installed from here yet.",
  outcome: {
    installed: "installed",
    failed: "failed",
    not_offered: "not offered to the device any more",
    terms: "waits for consent to its terms",
    interactive: "needs a user",
    restart_first: "needs a restart first",
    no_user: "nobody was signed in",
    needs_more: "needs another package that is not approved",
    no_file: "the installer file did not arrive intact",
    signature: "its signature is not the expected one, so it did not run",
    busy: "another installation was running; it is tried again in an hour",
  },
  status: ({ status, reason }) => {
    switch (status) {
      case "waiting":
        return `Waiting: ${
          {
            offline: "the device is not reachable",
            busy: "another operation runs on the device",
            support: "remote support is in progress on the device",
            halted: "an emergency stop is in force",
            window: "for the maintenance window",
            window_short: "the maintenance window is shorter than an hour",
            no_window: "the server has no maintenance window",
            denied: "whoever approved it has no right to this device any more",
          }[reason ?? ""] ?? "for the device"
        }`;
      case "pending":
        return "Preparing";
      case "installing":
        return "Installing";
      case "restart":
        return "Installed, waiting for a restart";
      case "verifying":
        return "Being checked with a new search";
      case "done":
        return "Installed and checked";
      case "cancelled":
        return reason === "restored"
          ? "Withdrawn when the server was restored"
          : "Withdrawn";
      case "refused":
        return "The agent refused it";
      case "failed":
        return (
          {
            still_missing: "Seemed installed but is still missing",
            some_failed: "Not every update was installed",
            interrupted: "The installation was interrupted",
            system: "Windows Update reported an error",
            no_user: "Nobody was signed in; it is tried again in an hour",
            unconfirmed: "It could not be checked within a day",
          }[reason ?? ""] ?? "Failed"
        );
    }
  },
};

export const patchCopy = { hu, en };
