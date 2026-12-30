import type { Language } from "../i18n";

/** An offline device cannot run anything, so only health checks are here. */
export const ANSWERED = [
  "health.services",
  "health.updates",
  "health.antivirus",
  "health.encryption",
  "health.storage",
] as const;
export const DELAYS = [0, 300, 900, 3600, 21_600];
export const PAUSES = [3600, 21_600, 86_400, 604_800];
export const LIMITS = [1, 2, 3, 4, 5];

export type NewRemediation = {
  alert_kind: string;
  severity: "warning" | "critical";
  level: "tenant" | "group";
  scope: string;
  script: string;
  version: number;
  parameters: Record<string, string>;
  delay_seconds: number;
  max_runs: number;
  pause_seconds: number;
  hourly: number;
  outside_window: boolean;
};
export type Remediation = {
  id: string;
  alert_kind: string;
  severity: "warning" | "critical";
  level: "tenant" | "group";
  scope: string | null;
  script: string;
  version: number;
  archived: boolean;
  operator: string;
  delay_seconds: number;
  max_runs: number;
  pause_seconds: number;
  hourly: number;
  outside_window: boolean;
  enabled: boolean;
  runs: number;
  failed: number;
};

const hu = {
  title: "Automatikus javítás",
  hint: "Ha egy gépen riasztás nyílik, a szabály magától lefuttat egy szkriptet. A riasztást nem a szkript zárja le, hanem a gép következő ellenőrzése.",
  create: "Új szabály",
  empty: "Nincs automatikus javítás beállítva.",
  saved: "A szabály elkészült.",
  switchedOn: "A szabály bekapcsolva.",
  switchedOff: "A szabály kikapcsolva; a várakozó futásait visszavonjuk.",
  removed: "A szabály törölve; a várakozó futásait visszavonjuk.",
  switchOn: "Bekapcsolás",
  switchOff: "Kikapcsolás",
  remove: "Törlés",
  off: "kikapcsolva",
  archived: "archivált szkript, nem fut",
  alert: "Riasztás",
  severity: "Legalább",
  warning: "figyelmeztetés",
  critical: "kritikus",
  scope: "Hatókör",
  whole: "Teljes ügyfél",
  group: (name: string) => `Csoport: ${name}`,
  delay: "Várakozás a riasztás után",
  atOnce: "azonnal",
  minutes: (count: number) => `${count} perc`,
  maxRuns: "Legfeljebb ennyiszer riasztásonként",
  pause: "Szünet ugyanazon a gépen",
  hourly: "Óránként legfeljebb ennyi gépen",
  outside: "Karbantartási ablakon kívül is futhat",
  answered: (script: string) => `Automatikus javítás: ${script}`,
  limits: (runs: number, pause: string, hourly: number) =>
    `riasztásonként legfeljebb ${runs} futás, ${pause} szünet, óránként legfeljebb ${hourly} gép`,
  used: (runs: number, failed: number) =>
    runs === 0
      ? "az elmúlt 30 napban nem futott"
      : `az elmúlt 30 napban ${runs} futás, ebből ${failed} sikertelen`,
};
const en: typeof hu = {
  title: "Automatic remediation",
  hint: "When an alert opens on a device, the rule runs a script by itself. The script does not close the alert; the device's next check does.",
  create: "New rule",
  empty: "No automatic remediation is set up.",
  saved: "The rule has been created.",
  switchedOn: "The rule is on.",
  switchedOff: "The rule is off; its waiting runs are being withdrawn.",
  removed: "The rule has been removed; its waiting runs are being withdrawn.",
  switchOn: "Turn on",
  switchOff: "Turn off",
  remove: "Remove",
  off: "off",
  archived: "archived script, does not run",
  alert: "Alert",
  severity: "At least",
  warning: "warning",
  critical: "critical",
  scope: "Scope",
  whole: "Whole customer",
  group: (name) => `Group: ${name}`,
  delay: "Wait after the alert",
  atOnce: "at once",
  minutes: (count) => `${count} minutes`,
  maxRuns: "At most this many times per alert",
  pause: "Pause on the same device",
  hourly: "At most this many devices an hour",
  outside: "May run outside the maintenance window",
  answered: (script) => `Automatic remediation: ${script}`,
  limits: (runs, pause, hourly) =>
    `at most ${runs} ${runs === 1 ? "run" : "runs"} per alert, ${pause} pause, at most ${hourly} ${hourly === 1 ? "device" : "devices"} an hour`,
  used: (runs, failed) =>
    runs === 0
      ? "has not run in the last 30 days"
      : `${runs} ${runs === 1 ? "run" : "runs"} in the last 30 days, ${failed} failed`,
};
export const remediationCopy: Record<Language, typeof hu> = { hu, en };
