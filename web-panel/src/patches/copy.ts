import type { PatchRun } from "./model";

type State = Pick<PatchRun, "status" | "reason">;

const hu = {
  title: "Windows-frissítések",
  hint: "A jóváhagyott frissítés a gép karbantartási ablakában települ. Kezdd egy próbacsoporttal, és csak utána hagyd jóvá mindenkinek. A jóváhagyás egy pontos verzióra szól.",
  handled: (count: number) => `${count} gép kezeli innen a frissítéseit.`,
  none: "Egyik gép sem jelentett hiányzó frissítést.",
  noDevices:
    "Még egyik gépen sincs bekapcsolva a frissítéskezelés. A gép rendszergazdája az agent „updates” beállításával kapcsolhatja be.",
  missingOn: (count: number) => `${count} gépen hiányzik`,
  severity: {
    critical: "kritikus",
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
  off: "Ezen a gépen nincs bekapcsolva a frissítéskezelés. A gép rendszergazdája az agent „updates” beállításával kapcsolhatja be.",
  linux: "Linux-gépek frissítését a rendszer még nem kezeli.",
  searched: (time: string) => `Utolsó sikeres keresés: ${time}`,
  notSearched: "Még nem futott sikeres keresés.",
  searchFailed: (code: string) =>
    `A legutóbbi keresés nem sikerült (${code}); a lista a korábbi állapotot mutatja.`,
  search: "Keresés most",
  searching: "Keresés kérve. Az eredmény percekig is eltarthat.",
  current: "Nem hiányzik frissítés.",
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
  } as Record<string, string>,
  status: ({ status, reason }: State): string => {
    switch (status) {
      case "waiting":
        return `Várakozik: ${
          {
            offline: "a gép nem érhető el",
            busy: "a gépen másik művelet fut",
            support: "távsegítés zajlik a gépen",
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
        return "Visszavonva";
      case "refused":
        return "Az agent elutasította";
      case "failed":
        return (
          {
            still_missing: "Telepítettnek látszott, de továbbra is hiányzik",
            some_failed: "Nem minden frissítés települt",
            interrupted: "A telepítés megszakadt",
            system: "A Windows Update hibát jelzett",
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
  title: "Windows updates",
  hint: "An approved update is installed in the device's maintenance window. Start with a trial group and approve it for everyone afterwards. An approval is for one exact revision.",
  handled: (count) =>
    count === 1
      ? "1 device gets its updates from here."
      : `${count} devices get their updates from here.`,
  none: "No device reported a missing update.",
  noDevices:
    'Update management is not turned on for any device yet. An administrator of the device turns it on with the agent\'s "updates" setting.',
  missingOn: (count) =>
    count === 1 ? "missing on 1 device" : `missing on ${count} devices`,
  severity: {
    critical: "critical",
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
  off: 'Update management is not turned on for this device. An administrator of the device turns it on with the agent\'s "updates" setting.',
  linux: "Updates of Linux devices are not managed yet.",
  searched: (time) => `Last successful search: ${time}`,
  notSearched: "No search has succeeded yet.",
  searchFailed: (code) =>
    `The latest search failed (${code}); the list shows the earlier state.`,
  search: "Search now",
  searching: "Search requested. The result may take minutes.",
  current: "No update is missing.",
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
  },
  status: ({ status, reason }) => {
    switch (status) {
      case "waiting":
        return `Waiting: ${
          {
            offline: "the device is not reachable",
            busy: "another operation runs on the device",
            support: "remote support is in progress on the device",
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
        return "Withdrawn";
      case "refused":
        return "The agent refused it";
      case "failed":
        return (
          {
            still_missing: "Seemed installed but is still missing",
            some_failed: "Not every update was installed",
            interrupted: "The installation was interrupted",
            system: "Windows Update reported an error",
          }[reason ?? ""] ?? "Failed"
        );
    }
  },
};

export const patchCopy = { hu, en };
