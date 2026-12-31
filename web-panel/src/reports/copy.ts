import type { Language } from "../i18n";
import type { Question } from "../tools/copy";

const hu = {
  title: "Riport",
  hint: "Az ügyfél gépeinek állapota egy időszakra: elérhetőség, riasztások, távsegítések, frissítések. Személynevet nem tartalmaz.",
  from: "Első nap",
  until: "Utolsó nap",
  language: "A riport nyelve",
  languages: { hu: "magyar", en: "angol" },
  pdf: "PDF letöltése",
  csv: "Táblázat (CSV) letöltése",
  range: "Az időszak 1 és 92 nap közötti lehet, és nem kezdődhet a jövőben.",
  made: "A riport elkészült.",
  schedules: "Rendszeres küldés e-mailben",
  schedulesHint:
    "Az időszak végét követő reggel 6 órakor megy ki PDF-ben. A levelet az üzemeltető levelezőszervere küldi.",
  none: "Nincs beállított küldés.",
  every: { week: "Hetente", month: "Havonta" },
  everyLabel: "Gyakoriság",
  recipients: "Címzettek (legfeljebb tíz, vesszővel elválasztva)",
  badRecipients: "Legalább egy, legfeljebb tíz helyes e-mail-címet adj meg.",
  add: "Küldés beállítása",
  added: "A küldés beállítva. Az első riport a folyó időszakról szól.",
  next: (at: string) => `következő: ${at}`,
  remove: "Leállítás",
  removed: "A küldés leállítva.",
  ask: (names: string): Question => ({
    title: "Leállítod ezt a küldést?",
    text: `${names}: több riport nem megy ki, a várakozó sem.`,
    action: "Leállítás",
  }),
  cancel: "Mégse",
  recent: "Legutóbbi küldések",
  status: {
    pending: "küldésre vár",
    sent: "elküldve",
    failed: "nem sikerült",
  },
  period: (from: string, days: number) => `${from}, ${days} nap`,
};

type ReportCopy = typeof hu;

const en: ReportCopy = {
  title: "Report",
  hint: "The state of the customer's devices over a time: reachability, alerts, remote support, updates. It names no people.",
  from: "First day",
  until: "Last day",
  language: "Language of the report",
  languages: { hu: "Hungarian", en: "English" },
  pdf: "Download PDF",
  csv: "Download table (CSV)",
  range:
    "The time can be between 1 and 92 days and cannot begin in the future.",
  made: "The report is made.",
  schedules: "Sent regularly by email",
  schedulesHint:
    "It goes out as a PDF at 6 in the morning after the period. The operator's mail server sends it.",
  none: "Nothing is set up to be sent.",
  every: { week: "Every week", month: "Every month" },
  everyLabel: "How often",
  recipients: "Recipients (ten at most, separated by commas)",
  badRecipients: "Give at least one and at most ten correct email addresses.",
  add: "Set up",
  added: "It is set up. The first report covers the running period.",
  next: (at) => `next: ${at}`,
  remove: "Stop",
  removed: "It is stopped.",
  ask: (names) => ({
    title: "Stop sending this?",
    text: `${names}: no more reports go out, not even one that waits.`,
    action: "Stop",
  }),
  cancel: "Cancel",
  recent: "Sent lately",
  status: { pending: "waiting", sent: "sent", failed: "failed" },
  period: (from, days) => `${from}, ${days} days`,
};

export const reportCopy: Record<Language, ReportCopy> = { hu, en };
