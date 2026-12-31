import type { Language } from "../i18n";
import type { Ability } from "./model";

const hu = {
  title: "Értesítések ezen az eszközön",
  hint: "Riasztáskor a telefon vagy a böngésző akkor is szól, ha a MIDAS nincs megnyitva. Csak arról kapsz értesítést, amit a jogaiddal a panelen is látnál.",
  abilities: {
    ready: "",
    install:
      "iPhone-on és iPaden előbb tedd ki a MIDAS-t a kezdőképernyőre: Megosztás, majd Főképernyőhöz adás. Utána onnan nyisd meg, és itt kapcsold be. iOS 16.4 vagy újabb kell hozzá.",
    blocked:
      "A böngészőben letiltottad az értesítéseket erre az oldalra. A böngésző webhelybeállításaiban engedélyezheted újra.",
    unsupported: "Ez a böngésző nem tud értesítést fogadni.",
  } as Record<Ability, string>,
  severity: "Miről szóljon?",
  severities: {
    critical: "Csak kritikus riasztásról",
    warning: "Figyelmeztetésről is",
  },
  details: "A gép neve és a hiba oka is látszódjon az értesítésben",
  detailsHint: "Zárolt képernyőn is olvasható lesz.",
  on: "Bekapcsolás ezen az eszközön",
  change: "Módosítás mentése",
  enabled: "Bekapcsolva. A próbaértesítéssel ellenőrizheted.",
  refused: "Nem engedélyezted az értesítést, ezért nincs bekapcsolva.",
  failed: "A böngésző nem tudott feliratkozni. Próbáld újra később.",
  many: "Legfeljebb tíz eszközre kérhetsz értesítést. Törölj egy régit.",
  list: "Bekapcsolt eszközeid",
  own: "ez az eszköz",
  withDetails: "részletekkel",
  trouble: "az utolsó értesítés nem ment el",
  test: "Próbaértesítés",
  tested: "Elküldve. Néhány másodpercen belül meg kell jelennie.",
  testFailed: "A próbaértesítés nem ment el.",
  remove: "Kikapcsolás",
  removed: "Kikapcsolva.",
};

type PushCopy = typeof hu;

const en: PushCopy = {
  title: "Notifications on this device",
  hint: "The phone or browser tells you about alerts even while MIDAS is not open. You only hear of what your rights would show you in the panel too.",
  abilities: {
    ready: "",
    install:
      "On an iPhone or iPad first put MIDAS on the Home Screen: Share, then Add to Home Screen. Then open it from there and turn this on. It needs iOS 16.4 or later.",
    blocked:
      "You blocked notifications for this page in the browser. You can allow them again in its site settings.",
    unsupported: "This browser cannot receive notifications.",
  },
  severity: "What about?",
  severities: {
    critical: "Critical alerts only",
    warning: "Warnings too",
  },
  details: "Show the name of the device and the cause in the notification",
  detailsHint: "It can be read on a locked screen too.",
  on: "Turn on for this device",
  change: "Save change",
  enabled: "Turned on. Send a test notification to check it.",
  refused: "You did not allow notifications, so they are not turned on.",
  failed: "The browser could not subscribe. Try again later.",
  many: "You can have notifications on ten devices at most. Remove an old one.",
  list: "Your devices",
  own: "this device",
  withDetails: "with details",
  trouble: "the last notification did not go out",
  test: "Test notification",
  tested: "Sent. It should show within a few seconds.",
  testFailed: "The test notification did not go out.",
  remove: "Turn off",
  removed: "Turned off.",
};

export const pushCopy: Record<Language, PushCopy> = { hu, en };
