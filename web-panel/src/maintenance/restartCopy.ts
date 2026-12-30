import type { RestartView } from "./restart";

type State = Pick<RestartView, "status" | "reason">;

const hu = {
  title: "Újraindítás",
  offered:
    "A gép az operációs rendszer szokásos újraindításával indul újra. A bejelentkezett felhasználók előtte figyelmeztetést kapnak, a lekapcsolódott munkamenetek nem; a nem mentett munka elvész.",
  off: "Ezen a gépen nincs bekapcsolva a távoli újraindítás. A gép rendszergazdája az agent „restarts” beállításával kapcsolhatja be.",
  linux:
    "Linuxon az agent korlátozott fiókkal fut, ezért nem tudja újraindítani a gépet.",
  notice: "Figyelmeztetés az újraindítás előtt",
  postponements: "A felhasználó ennyiszer halaszthatja",
  noPostponement: "Nem halaszthatja",
  times: (count: number) => `${count} alkalommal, egyenként 1 órával`,
  wait: "Várakozás a gépre és az ablakra legfeljebb",
  outside: "Karbantartási ablakon kívül is újraindulhat",
  outsideHint:
    "Szerveren különösen gondold meg: a szolgáltatásai az újraindítás alatt nem érhetők el.",
  confirm: (name: string) => `Megerősítésül írd be a gép nevét: ${name}`,
  request: "Újraindítás kérése",
  requesting: "Kérés küldése…",
  passkey:
    "Az újraindításhoz friss passkey-megerősítés kell. Erősítsd meg, majd kérd újra.",
  exists: "A géphez már tartozik folyamatban lévő újraindítás.",
  recent: "Korábbi újraindítások",
  none: "Ezen a gépen még nem kértek újraindítást.",
  withdraw: "Visszavonás",
  withdrawing: "Visszavonás kérve…",
  postponed: (done: number, allowed: number) =>
    `Halasztva: ${done} / ${allowed}`,
  next: (time: string) => `Következő próbálkozás: ${time}`,
  duration: (seconds: number) =>
    seconds < 3_600
      ? `${seconds / 60} perc`
      : seconds < 86_400
        ? `${seconds / 3_600} óra`
        : `${seconds / 86_400} nap`,
  status: ({ status, reason }: State): string => {
    switch (status) {
      case "waiting":
        return `Várakozik: ${
          {
            offline: "a gép nem érhető el",
            busy: "a gépen szkript fut",
            support: "távsegítés zajlik a gépen",
            halted: "vészleállítás van érvényben",
            window: "a karbantartási ablakra",
            window_short: "a figyelmeztetés hosszabb a karbantartási ablaknál",
            no_window: "a szervernek nincs karbantartási ablaka",
            not_offered: "a gépen nincs bekapcsolva az újraindítás",
            postponed: "a felhasználó elhalasztotta",
          }[reason ?? ""] ?? "a gépre"
        }`;
      case "warning":
        return "A felhasználók figyelmeztetése folyik";
      case "restarting":
        return "Újraindul; a visszatérésére várunk";
      case "returned":
        return "Újraindult és visszatért";
      case "cancelled":
        return reason === "restored"
          ? "Visszavonva a szerver visszaállításakor"
          : "Visszavonva vagy megszakítva";
      case "expired":
        return "Lejárt, nem indult újra";
      case "refused":
        return reason === "denied"
          ? "Nem indult újra: megszűnt a jogosultság"
          : "Nem indult újra: az agent elutasította";
      case "failed":
        return (
          {
            not_returned: "A gép nem tért vissza 15 percen belül",
            not_restarted: "A gép elérhető, de nem indult újra",
            not_accepted: "Az operációs rendszer nem fogadta el",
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
  title: "Restart",
  offered:
    "The device restarts through the operating system's ordinary restart. Signed-in users are warned first, disconnected sessions are not; unsaved work is lost.",
  off: 'Remote restarts are not turned on for this device. An administrator of the device turns them on with the agent\'s "restarts" setting.',
  linux:
    "On Linux the agent runs under a restricted account, so it cannot restart the device.",
  notice: "Warning before the restart",
  postponements: "The user may postpone it",
  noPostponement: "Not at all",
  times: (count) =>
    count === 1 ? "once, by 1 hour" : `${count} times, by 1 hour each`,
  wait: "Wait for the device and its window at most",
  outside: "May also restart outside the maintenance window",
  outsideHint:
    "Consider this carefully on a server: its services are not reachable during the restart.",
  confirm: (name) => `To confirm, type the device's name: ${name}`,
  request: "Request restart",
  requesting: "Sending request…",
  passkey:
    "A restart needs a fresh passkey confirmation. Confirm, then request it again.",
  exists: "This device already has a restart in progress.",
  recent: "Earlier restarts",
  none: "No restart was requested for this device yet.",
  withdraw: "Withdraw",
  withdrawing: "Withdrawal requested…",
  postponed: (done, allowed) => `Postponed: ${done} of ${allowed}`,
  next: (time) => `Next attempt: ${time}`,
  duration: (seconds) => {
    const [count, unit] =
      seconds < 3_600
        ? [seconds / 60, "minute"]
        : seconds < 86_400
          ? [seconds / 3_600, "hour"]
          : [seconds / 86_400, "day"];
    return `${count} ${unit}${count === 1 ? "" : "s"}`;
  },
  status: ({ status, reason }) => {
    switch (status) {
      case "waiting":
        return `Waiting: ${
          {
            offline: "the device is not reachable",
            busy: "a script runs on the device",
            support: "remote support is in progress on the device",
            halted: "an emergency stop is in force",
            window: "for the maintenance window",
            window_short: "the warning is longer than the maintenance window",
            no_window: "the server has no maintenance window",
            not_offered: "restarts are not turned on for the device",
            postponed: "the user postponed it",
          }[reason ?? ""] ?? "for the device"
        }`;
      case "warning":
        return "Users are being warned";
      case "restarting":
        return "Restarting; waiting for its return";
      case "returned":
        return "Restarted and returned";
      case "cancelled":
        return reason === "restored"
          ? "Withdrawn when the server was restored"
          : "Withdrawn or interrupted";
      case "expired":
        return "Expired without a restart";
      case "refused":
        return reason === "denied"
          ? "Not restarted: the permission is gone"
          : "Not restarted: the agent refused it";
      case "failed":
        return (
          {
            not_returned: "The device did not return within 15 minutes",
            not_restarted: "The device is reachable but did not restart",
            not_accepted: "The operating system did not accept it",
          }[reason ?? ""] ?? "Failed"
        );
    }
  },
};

export const restartCopy = { hu, en };
