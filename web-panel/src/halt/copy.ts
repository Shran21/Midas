import type { Language } from "../i18n";
import type { Question } from "../tools/copy";
import type { Ended } from "./model";

type HaltText = {
  title: string;
  tenantHint: string;
  platformHint: string;
  reason: string;
  reasonHint: string;
  start: string;
  lift: string;
  cancel: string;
  startQuestion: (scope: string) => Question;
  liftQuestion: (scope: string) => Question;
  everyone: string;
  active: (scope: string) => string;
  since: (who: string, at: string) => string;
  unknown: string;
  stays: string;
  otherScope: string;
  ended: (what: string) => string;
  nothing: string;
  counts: Record<keyof Ended, (count: number) => string>;
};

export const haltCopy: Record<Language, HaltText> = {
  hu: {
    title: "Vészleállítás",
    tenantHint:
      "Gyanús tevékenységnél egy lépésben leállítja a távsegítést, a terminálokat, a háttéreszközöket, a futó szkripteket és a függő újraindításokat ennél az ügyfélnél, és feloldásig semmi új nem indulhat. A megfigyelés, a riasztás és az audit tovább működik.",
    platformHint:
      "Minden ügyfélnél egyszerre állít le mindent, és feloldásig sehol sem indulhat új művelet. A megfigyelés, a riasztás és az audit tovább működik.",
    reason: "Ok",
    reasonHint: "Az auditba kerül, és minden kezelő látja.",
    start: "Minden művelet leállítása",
    lift: "Feloldás",
    cancel: "Mégse",
    startQuestion: (scope) => ({
      title: "Leállítasz mindent?",
      text: `Érintett: ${scope} – a futó munkamenetek és szkriptek azonnal megszakadnak, és feloldás után sem folytatódnak. A már elkezdett frissítés-telepítés végigfut, mert félbehagyva sérült rendszert hagyna.`,
      action: "Leállítás",
    }),
    liftQuestion: (scope) => ({
      title: "Feloldod a vészleállítást?",
      text: `Érintett: ${scope} – ezután ismét indulhatnak műveletek, és az ütemezett munkák folytatódnak, ha a határidejük még nem járt le.`,
      action: "Feloldás",
    }),
    everyone: "minden ügyfél",
    active: (scope) => `Vészleállítás van érvényben (${scope}).`,
    since: (who, at) => `Indította: ${who}, ${at}`,
    unknown: "ismeretlen kezelő",
    stays:
      "Feloldásig nem indul távsegítés, szkript, frissítés vagy más művelet.",
    otherScope:
      "Ezt a leállítást a platformadminisztrátor rendelte el minden ügyfélre; csak ő oldhatja fel.",
    ended: (what) => `Leállítva: ${what}.`,
    nothing: "Nem futott semmi, amit le kellett volna állítani.",
    counts: {
      remote: (count) => `${count} távsegítés`,
      terminals: (count) => `${count} terminál vagy háttéreszköz`,
      scripts: (count) => `${count} szkript`,
      restarts: (count) => `${count} újraindítás`,
      joins: (count) => `${count} tartományba léptetés`,
    },
  },
  en: {
    title: "Emergency stop",
    tenantHint:
      "On suspicious activity this ends remote support, terminals, background tools, running scripts and pending restarts of this customer in one step, and nothing new can start until it is lifted. Monitoring, alerts and the audit go on.",
    platformHint:
      "Ends everything at every customer at once, and nothing new can start anywhere until it is lifted. Monitoring, alerts and the audit go on.",
    reason: "Reason",
    reasonHint: "Goes into the audit, and every operator sees it.",
    start: "Stop all operations",
    lift: "Lift",
    cancel: "Cancel",
    startQuestion: (scope) => ({
      title: "Stop everything?",
      text: `Concerns: ${scope} – running sessions and scripts break off at once and do not continue after the stop is lifted. An update installation that has begun runs to its end, because breaking it off would leave a damaged system.`,
      action: "Stop",
    }),
    liftQuestion: (scope) => ({
      title: "Lift the emergency stop?",
      text: `Concerns: ${scope} – operations can start again, and scheduled work goes on if its time has not run out yet.`,
      action: "Lift",
    }),
    everyone: "every customer",
    active: (scope) => `An emergency stop is in force (${scope}).`,
    since: (who, at) => `Started by ${who}, ${at}`,
    unknown: "an unknown operator",
    stays:
      "Until it is lifted no remote support, script, update or other operation starts.",
    otherScope:
      "A platform administrator ordered this stop for every customer; only they can lift it.",
    ended: (what) => `Stopped: ${what}.`,
    nothing: "Nothing was running that had to be stopped.",
    counts: {
      remote: (count) => `${count} remote support`,
      terminals: (count) => `${count} terminal or background tool`,
      scripts: (count) => `${count} script`,
      restarts: (count) => `${count} restart`,
      joins: (count) => `${count} domain join`,
    },
  },
};
