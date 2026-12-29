import { clock, dayNames, type Level, opensOn, type WindowSpec } from "./model";

function described(language: "hu" | "en", spec: WindowSpec, length: string) {
  const days =
    spec.days === 127
      ? language === "hu"
        ? "minden nap"
        : "every day"
      : dayNames(language)
          .filter((_, day) => opensOn(spec.days, day))
          .join(", ");
  return `${days} ${clock(spec.start_minute)}, ${length} (${spec.zone})`;
}

const hu = {
  title: "Karbantartási ablakok",
  hint: "Ütemezett munka csak az ablakban indul, és csak akkor, ha a vége előtt be is fejeződik. A csoport ablaka erősebb a telephelyénél, az pedig az ügyfélénél. Szerveren ablak nélkül nem indul ütemezett munka.",
  level: { tenant: "Ügyfél", site: "Telephely", group: "Csoport" } as Record<
    Level,
    string
  >,
  inherits: "Nincs saját ablaka",
  edit: "Szerkesztés",
  set: "Ablak megadása",
  remove: "Ablak törlése",
  days: "Napok",
  start: "Kezdés (helyi idő)",
  length: "Hossz",
  zone: "Időzóna",
  duration: (minutes: number) =>
    minutes < 60 ? `${minutes} perc` : `${minutes / 60} óra`,
  describe: (spec: WindowSpec): string =>
    described("hu", spec, hu.duration(spec.duration_minutes)),
  save: "Mentés",
  saving: "Mentés…",
  cancel: "Mégse",
  saved: "A karbantartási ablak mentve.",
  removed: "A karbantartási ablak törölve.",
  noDay: "Válassz legalább egy napot.",
  noStart: "Adj meg érvényes kezdési időt.",
  device: "Karbantartási ablak",
  openUntil: (time: string) => `Nyitva eddig: ${time}`,
  opensAt: (time: string) => `Zárva, következő nyitás: ${time}`,
  from: (level: string, name: string) => `Forrás: ${level}, ${name}`,
  required:
    "Ennek a szervernek nincs karbantartási ablaka, ezért ütemezett munka nem indul rajta.",
  anytime: "Nincs karbantartási ablak: ütemezett munka bármikor indulhat.",
};

const en: {
  [Key in keyof typeof hu]: (typeof hu)[Key] extends string
    ? string
    : (typeof hu)[Key];
} = {
  title: "Maintenance windows",
  hint: "Scheduled work starts only within the window, and only when it also ends before the window closes. A group's window takes precedence over the site's, and that over the customer's. On a server without a window no scheduled work starts.",
  level: { tenant: "Customer", site: "Site", group: "Group" },
  inherits: "No window of its own",
  edit: "Edit",
  set: "Set window",
  remove: "Remove window",
  days: "Days",
  start: "Start (local time)",
  length: "Length",
  zone: "Time zone",
  duration: (minutes) =>
    minutes < 60
      ? `${minutes} minutes`
      : `${minutes / 60} ${minutes === 60 ? "hour" : "hours"}`,
  describe: (spec) => described("en", spec, en.duration(spec.duration_minutes)),
  save: "Save",
  saving: "Saving…",
  cancel: "Cancel",
  saved: "The maintenance window is saved.",
  removed: "The maintenance window is removed.",
  noDay: "Select at least one day.",
  noStart: "Enter a valid start time.",
  device: "Maintenance window",
  openUntil: (time) => `Open until ${time}`,
  opensAt: (time) => `Closed, opens next at ${time}`,
  from: (level, name) => `Source: ${level}, ${name}`,
  required:
    "This server has no maintenance window, so no scheduled work starts on it.",
  anytime: "No maintenance window: scheduled work may start at any time.",
};

export const maintenanceCopy = { hu, en };
