import type { Language } from "../i18n";
import type { Stage, Status } from "./model";

type ReleaseCopy = {
  title: string;
  hint: string;
  off: string;
  empty: string;
  add: string;
  cancel: string;
  files: string;
  filesHint: string;
  upload: string;
  uploading: (name: string, percent: number) => string;
  added: string;
  problems: { description: string; missing: (name: string) => string };
  refused: string;
  exists: string;
  fleet: string;
  devices: (count: number) => string;
  unknown: string;
  stages: Record<Stage, string>;
  failures: string;
  go: Partial<Record<Stage, string>>;
  stop: string;
  stopAsk: (version: string) => string;
  stopWarning: string;
  moved: string;
  returnTo: (version: string) => string;
  results: Record<Status, (count: number) => string>;
  waits: (list: string) => string;
  waiting: Record<string, string>;
  rings: {
    title: string;
    hint: string;
    levels: Record<"tenant" | "site" | "group", string>;
    inherit: string;
    names: [string, string, string];
    standard: string;
    label: (name: string) => string;
    saved: string;
  };
};

export const releaseCopy: Record<Language, ReleaseCopy> = {
  hu: {
    title: "Agentkiadások",
    hint: "Az új agent előbb a tesztgépekre, majd a pilotra, végül minden gépre kerül. Minden lépésről te döntesz. Ha egy kiadás hibát okoz, a gép visszaáll az előző verzióra, a kiadás pedig magától leáll.",
    off: "Ez a szerver kiadói kulcs vagy csomagtár nélkül működik, ezért nem frissít agentet.",
    empty: "Még nincs feltöltött kiadás.",
    add: "Kiadás feltöltése",
    cancel: "Mégse",
    files: "A kiadás leírása (.release) és telepítői",
    filesHint:
      "Egyszerre jelöld ki mindet. Az aláírást a szerver és minden agent ellenőrzi.",
    upload: "Feltöltés",
    uploading: (name, percent) => `${name}: ${percent}%`,
    added: "A kiadás feltöltve. A tesztgépekre még nem ment ki.",
    problems: {
      description: "Hiányzik vagy hibás a .release fájl.",
      missing: (name) =>
        `Hiányzik vagy eltérő méretű ez a telepítő: ${name}. Jelöld ki ezt is.`,
    },
    refused:
      "A szerver nem fogadta el: az aláírás nem az ismert kiadóé, vagy egy fájl nem az aláírt.",
    exists: "Ez a verzió már fent van.",
    fleet: "Futó verziók",
    devices: (count) => `${count} gép`,
    unknown:
      "nincs feltöltve a kiadása, ezért ezek a gépek nem frissíthetők: nem lenne hová visszaállniuk",
    stages: {
      uploading: "feltöltés alatt",
      ready: "kész, még nem ment ki",
      test: "tesztgépeken",
      pilot: "a pilotban is",
      all: "minden gépen",
      stopped: "leállítva",
    },
    failures: "leállt, mert hibát okozott",
    go: {
      test: "Mehet a tesztgépekre",
      pilot: "Mehet a pilotra",
      all: "Mehet mindenhova",
    },
    stop: "Leállítás",
    stopAsk: (version) => `Leállítod a(z) ${version} kiadást?`,
    stopWarning:
      "Több gép nem kapja meg, és ez a kiadás később sem indítható újra. Ahol már fut, ott marad.",
    moved: "A kiadás továbblépett.",
    returnTo: (version) => `visszaállás legfeljebb eddig: ${version}`,
    results: {
      offered: (count) => `${count} letölti`,
      installing: (count) => `${count} telepíti`,
      done: (count) => `${count} kész`,
      refused: (count) => `${count} elutasította`,
      returned: (count) => `${count} visszaállt`,
      failed: (count) => `${count} hibázott`,
    },
    waits: (list) => `Várakozik: ${list}`,
    waiting: {
      offline: "nem érhető el",
      busy: "dolgoznak rajta",
      queue: "sorra kerül",
      halted: "vészleállítás alatt",
      window: "a karbantartási ablakára",
      no_window: "szerver karbantartási ablak nélkül",
      window_short: "túl rövid a karbantartási ablaka",
      not_offered: "ki van kapcsolva a gépen",
    },
    rings: {
      title: "Agentfrissítési kör",
      hint: "Ezek a gépek kapják meg előbb vagy később az agent új verzióját. A csoport beállítása erősebb a telephelyénél, a telephelyé az ügyfélénél.",
      levels: { tenant: "Ügyfél", site: "Telephely", group: "Csoport" },
      inherit: "Örökölt",
      names: ["Tesztgépek", "Pilot", "A többi gép"],
      standard: "Alapértelmezett (a többi gép)",
      label: (name) => `Frissítési kör: ${name}`,
      saved: "A frissítési kör módosult.",
    },
  },
  en: {
    title: "Agent releases",
    hint: "A new agent goes to the test devices first, then to the pilot, and to every device in the end. Each step is your decision. When a release does harm, the device returns to the version before, and the release stops by itself.",
    off: "This server runs without a publisher's key or a package library, so it updates no agents.",
    empty: "No release has been uploaded yet.",
    add: "Upload a release",
    cancel: "Cancel",
    files: "The description of the release (.release) and its installers",
    filesHint:
      "Select all of them at once. The server and every agent check the signature.",
    upload: "Upload",
    uploading: (name, percent) => `${name}: ${percent}%`,
    added: "The release is uploaded. It has not gone to the test devices yet.",
    problems: {
      description: "The .release file is missing or broken.",
      missing: (name) =>
        `This installer is missing or has another size: ${name}. Select it as well.`,
    },
    refused:
      "The server did not accept it: the signature is not a known publisher's, or a file is not the signed one.",
    exists: "This version is there already.",
    fleet: "Versions in use",
    devices: (count) => `${count} ${count === 1 ? "device" : "devices"}`,
    unknown:
      "its release is not uploaded, so these devices cannot be updated: they would have nothing to return to",
    stages: {
      uploading: "being uploaded",
      ready: "ready, not sent out yet",
      test: "on the test devices",
      pilot: "in the pilot as well",
      all: "on every device",
      stopped: "stopped",
    },
    failures: "stopped because it did harm",
    go: {
      test: "Send to the test devices",
      pilot: "Send to the pilot",
      all: "Send to every device",
    },
    stop: "Stop",
    stopAsk: (version) => `Stop release ${version}?`,
    stopWarning:
      "No more devices get it, and this release cannot be started again. Where it runs already, it stays.",
    moved: "The release went one step further.",
    returnTo: (version) => `returns as far back as ${version}`,
    results: {
      offered: (count) => `${count} downloading`,
      installing: (count) => `${count} installing`,
      done: (count) => `${count} done`,
      refused: (count) => `${count} refused`,
      returned: (count) => `${count} returned`,
      failed: (count) => `${count} failed`,
    },
    waits: (list) => `Waiting: ${list}`,
    waiting: {
      offline: "offline",
      busy: "in use",
      queue: "queued",
      halted: "under an emergency stop",
      window: "for the maintenance window",
      no_window: "servers without a maintenance window",
      window_short: "the maintenance window is too short",
      not_offered: "turned off on the device",
    },
    rings: {
      title: "Agent update ring",
      hint: "These devices get a new version of the agent earlier or later. The setting of a group is stronger than that of its site, and the site's stronger than the customer's.",
      levels: { tenant: "Customer", site: "Site", group: "Group" },
      inherit: "Inherited",
      names: ["Test devices", "Pilot", "The other devices"],
      standard: "Default (the other devices)",
      label: (name) => `Update ring: ${name}`,
      saved: "The update ring has changed.",
    },
  },
};
