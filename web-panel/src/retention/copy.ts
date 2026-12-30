import type { Language } from "../i18n";
import type { Key } from "./model";

type RetentionCopy = {
  title: string;
  hint: string;
  labels: Record<Key, string>;
  hints: Record<Key, string>;
  range: (least: number, most: number) => string;
  save: string;
  saved: string;
};

export const retentionCopy: Record<Language, RetentionCopy> = {
  hu: {
    title: "Adatmegőrzés",
    hint: "A lejárt adatokat a szerver óránként, véglegesen törli. Az auditnapló és a kezelt gépek leltára megmarad.",
    labels: {
      "retention.output_days": "Szkriptek kimenete (nap)",
      "retention.history_days": "Lezárt előzmények (nap)",
    },
    hints: {
      "retention.output_days": "A futás ténye és eredménye megmarad.",
      "retention.history_days":
        "Futások, terminálok, újraindítások, frissítések, tartományba léptetések, riasztások, kapcsolatok; a már nem kezelt gépek leltára.",
    },
    range: (least, most) => `${least} és ${most} nap között adható meg.`,
    save: "Mentés",
    saved: "A megőrzési idő módosult.",
  },
  en: {
    title: "Data retention",
    hint: "Every hour the server deletes expired data for good. The audit log and the inventory of managed devices stay.",
    labels: {
      "retention.output_days": "Output of scripts (days)",
      "retention.history_days": "Finished history (days)",
    },
    hints: {
      "retention.output_days": "That a script ran and how it ended stays.",
      "retention.history_days":
        "Runs, terminals, restarts, updates, domain joins, alerts, connections; the inventory of devices no longer managed.",
    },
    range: (least, most) => `Give between ${least} and ${most} days.`,
    save: "Save",
    saved: "The retention time has changed.",
  },
};
