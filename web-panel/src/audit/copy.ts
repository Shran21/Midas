import type { Language } from "../i18n";
import type { AuditCopy, AuditRecord, Verdict } from "./model";

type AuditText = {
  tenantHint: string;
  platformHint: string;
  empty: string;
  all: string;
  action: string;
  outcome: string;
  outcomes: Record<AuditRecord["outcome"], string>;
  from: string;
  to: string;
  time: string;
  actor: string;
  target: string;
  details: string;
  system: string;
  unknown: string;
  subject: string;
  source: string;
  yes: string;
  no: string;
  older: string;
  verifyTitle: string;
  verifyHint: string;
  verify: string;
  verifying: string;
  entries: (count: string) => string;
  verdicts: Record<Verdict, string>;
  invalidAt: (sequence: number) => string;
  checkpoint: (number: number, at: string, length: number) => string;
  noCheckpoint: string;
  sinks: Record<AuditCopy["sink"], string>;
  supplied: (number: number, at: string) => string;
  never: string;
  waiting: (count: number) => string;
  actions: Record<string, string>;
};

export const auditCopy: Record<Language, AuditText> = {
  hu: {
    tenantHint:
      "Az ügyfélhez tartozó döntések és műveletek, a legújabbtól visszafelé. A napló csak bővülhet; jelszó, kód vagy kulcs nem kerül bele.",
    platformHint:
      "Belépések és az egész MIDAS-t érintő változások. Az ügyfelek saját naplója az ügyfélnél van.",
    empty: "Nincs a szűrésnek megfelelő bejegyzés.",
    all: "Mind",
    action: "Művelet",
    outcome: "Eredmény",
    outcomes: {
      success: "Sikeres",
      denied: "Elutasítva",
      failure: "Sikertelen",
    },
    from: "Ettől a naptól",
    to: "Eddig a napig",
    time: "Időpont",
    actor: "Végrehajtó",
    target: "Érintett",
    details: "Részletek",
    system: "Rendszer",
    unknown: "Ismeretlen",
    subject: "Technikus",
    source: "Cím",
    yes: "igen",
    no: "nem",
    older: "Régebbiek betöltése",
    verifyTitle: "A napló sértetlensége",
    verifyHint:
      "A MIDAS újraszámolja a láncot, és összeveti a legutóbbi aláírt ellenőrzőponttal. Valódi bizonyítékot a szerveren kívül őrzött ellenőrzőpontok adnak.",
    verify: "Ellenőrzés",
    verifying: "Ellenőrzés…",
    entries: (count) => `${count} bejegyzés`,
    verdicts: {
      covered:
        "A lánc ép, egyezik az ellenőrzőponttal, és minden külső példány naprakész.",
      late: "A lánc ép, de egy külső példány elmaradásban van.",
      local:
        "A lánc ép, de nincs róla külső példány. A napló végének levágása így észrevétlen maradhat.",
      contradicted:
        "A lánc önmagában ép, de nem egyezik az aláírt ellenőrzőponttal: a naplót utólag megváltoztatták.",
      broken: "A lánc megszakadt: egy bejegyzést átírtak vagy töröltek.",
    },
    invalidAt: (sequence) => `Az első hibás bejegyzés: ${sequence}.`,
    checkpoint: (number, at, length) =>
      `${number}. ellenőrzőpont, ${at}: ${length} bejegyzésig`,
    noCheckpoint: "Ehhez a naplóhoz még nem készült ellenőrzőpont.",
    sinks: {
      folder: "Külső mappa",
      https: "HTTPS-fogadó",
      mail: "E-mail",
    },
    supplied: (number, at) => `a ${number}. ellenőrzőpontig, ${at}`,
    never: "még semmit sem kapott meg",
    waiting: (count) => `${count} kézbesítésre vár`,
    actions: {
      "auth.sign_in": "Belépés",
      "auth.sign_out": "Kijelentkezés",
      "auth.passkey_register": "Passkey regisztrálása",
      "session.revoke": "Munkamenet visszavonása",
      "setup.complete": "Első beállítás befejezése",
      "tenant.create": "Ügyfél létrehozása",
      "access.membership_set": "Ügyféltagság módosítása",
      "access.role_create": "Szerep létrehozása",
      "access.role_assign": "Szerep kiosztása",
      "access.role_unassign": "Szerep visszavonása",
      "access.override_set": "Egyedi engedély beállítása",
      "access.override_remove": "Egyedi engedély törlése",
      "access.operator_create": "Technikus létrehozása",
      "access.platform_admin_set": "Platformadminisztrátori jog módosítása",
      "access.directory_configure": "Címtáras belépés beállítása",
      "access.directory_group_map": "Címtárcsoport hozzárendelése",
      "inventory.site_create": "Telephely létrehozása",
      "inventory.group_create": "Csoport létrehozása",
      "inventory.group_member_add": "Gép felvétele csoportba",
      "inventory.group_member_remove": "Gép kivétele csoportból",
      "device.enroll_token_create": "Beiratkozási token kiadása",
      "device.enroll_request": "Beiratkozási kérelem",
      "device.enroll_approve": "Beiratkozás jóváhagyása",
      "device.enroll_reject": "Beiratkozás elutasítása",
      "device.revoke": "Gép visszavonása",
      "device.refresh": "Állapotfrissítés kérése",
      "directory.connector_set": "Címtár-connector beállítása",
      "policy.set": "Szabályzat beállítása",
      "policy.clear": "Szabályzat törlése",
      "maintenance.window_set": "Karbantartási ablak beállítása",
      "maintenance.window_clear": "Karbantartási ablak törlése",
      "alert.acknowledge": "Riasztás nyugtázása",
      "alert.recipients_set": "Riasztási címzettek módosítása",
      "alert.channel_add": "Riasztási csatorna felvétele",
      "alert.channel_remove": "Riasztási csatorna törlése",
      "alert.channel_test": "Riasztási csatorna próbája",
      "remote.request": "Távvezérlés kérése",
      "remote.grant_issued": "Távvezérlési engedély kiadása",
      "remote.grant_prepare": "Távvezérlési engedély előkészítése",
      "remote.grant_delivery": "Távvezérlési engedély kézbesítése",
      "remote.consent": "Helyi döntés a távvezérlésről",
      "remote.media": "Képkapcsolat",
      "remote.session_end": "Távvezérlés vége",
      "remote.transfer": "Átvitel távsegítésben",
      "remote.chat": "Üzenet távsegítésben",
      "remote.sessions_read": "Munkamenetek lekérdezése",
      "remote.unattended_policy_set": "Felügyelet nélküli elérés szabálya",
      "package.add": "Telepítőcsomag feltöltése",
      "package.archive": "Telepítőcsomag archiválása",
      "patches.approve": "Frissítés jóváhagyása",
      "patches.withdraw": "Frissítés jóváhagyásának visszavonása",
      "patches.install": "Frissítés telepítése",
      "patches.end": "Frissítés eredménye",
      "restart.request": "Újraindítás kérése",
      "restart.granted": "Újraindítás engedélye",
      "restart.postpone": "Újraindítás elhalasztása",
      "restart.end": "Újraindítás eredménye",
      "script.create": "Szkript létrehozása",
      "script.version_add": "Szkript új verziója",
      "script.change": "Szkript módosítása",
      "script.archive": "Szkript archiválása",
      "script.job_create": "Szkript ütemezése",
      "script.job_cancel": "Ütemezés leállítása",
      "script.run_request": "Szkript futtatásának kérése",
      "script.run_granted": "Szkript futtatási engedélye",
      "script.run_end": "Szkript eredménye",
      "remediation.create": "Automatikus javítás felvétele",
      "remediation.change": "Automatikus javítás módosítása",
      "terminal.open": "Terminál megnyitása",
      "terminal.stop": "Terminál leállítása",
      "terminal.end": "Terminál vége",
      "tools.open": "Háttéreszközök megnyitása",
      "tools.end": "Háttéreszközök lezárása",
      "files.download": "Fájl letöltése a gépről",
      "files.upload": "Fájl feltöltése a gépre",
      "files.change": "Fájlművelet a gépen",
      "process.end": "Folyamat leállítása",
      "service.change": "Szolgáltatás állapotának módosítása",
      "domain.check": "Tartományi előellenőrzés",
      "domain.join_request": "Tartományba léptetés kérése",
      "domain.join_grant": "Tartományba léptetés engedélye",
      "domain.join_end": "Tartományba léptetés eredménye",
      "domain.join_verify": "Tartományi tagság igazolása",
      "emergency.stop": "Vészleállítás indítása",
      "emergency.lift": "Vészleállítás feloldása",
      "server.restore": "Szerver visszaállítása mentésből",
    },
  },
  en: {
    tenantHint:
      "Decisions and actions of this customer, newest first. The log can only grow; no password, code or key ever gets into it.",
    platformHint:
      "Sign-ins and changes that concern MIDAS as a whole. Each customer's own log is with the customer.",
    empty: "No entry matches the filter.",
    all: "All",
    action: "Action",
    outcome: "Result",
    outcomes: { success: "Succeeded", denied: "Denied", failure: "Failed" },
    from: "From this day",
    to: "To this day",
    time: "Time",
    actor: "Done by",
    target: "Concerns",
    details: "Details",
    system: "System",
    unknown: "Unknown",
    subject: "Technician",
    source: "Address",
    yes: "yes",
    no: "no",
    older: "Load older entries",
    verifyTitle: "Integrity of the log",
    verifyHint:
      "MIDAS recomputes the chain and compares it with the latest signed checkpoint. Real proof comes from checkpoints kept outside the server.",
    verify: "Verify",
    verifying: "Verifying…",
    entries: (count) => `${count} entries`,
    verdicts: {
      covered:
        "The chain is intact, agrees with the checkpoint, and every outside copy is up to date.",
      late: "The chain is intact, but an outside copy is behind.",
      local:
        "The chain is intact, but there is no copy outside. Cutting off the end of the log could go unnoticed.",
      contradicted:
        "The chain itself is intact but does not agree with the signed checkpoint: the log was changed afterwards.",
      broken: "The chain is broken: an entry was rewritten or removed.",
    },
    invalidAt: (sequence) => `First invalid entry: ${sequence}.`,
    checkpoint: (number, at, length) =>
      `Checkpoint ${number}, ${at}: up to entry ${length}`,
    noCheckpoint: "There is no checkpoint for this log yet.",
    sinks: {
      folder: "Outside folder",
      https: "HTTPS receiver",
      mail: "E-mail",
    },
    supplied: (number, at) => `up to checkpoint ${number}, ${at}`,
    never: "has received nothing yet",
    waiting: (count) => `${count} waiting for delivery`,
    actions: {
      "auth.sign_in": "Sign-in",
      "auth.sign_out": "Sign-out",
      "auth.passkey_register": "Passkey registered",
      "session.revoke": "Session revoked",
      "setup.complete": "First setup completed",
      "tenant.create": "Customer created",
      "access.membership_set": "Customer membership changed",
      "access.role_create": "Role created",
      "access.role_assign": "Role assigned",
      "access.role_unassign": "Role withdrawn",
      "access.override_set": "Individual permission set",
      "access.override_remove": "Individual permission removed",
      "access.operator_create": "Technician created",
      "access.platform_admin_set": "Platform administrator right changed",
      "access.directory_configure": "Directory sign-in configured",
      "access.directory_group_map": "Directory group mapped",
      "inventory.site_create": "Site created",
      "inventory.group_create": "Group created",
      "inventory.group_member_add": "Device added to a group",
      "inventory.group_member_remove": "Device removed from a group",
      "device.enroll_token_create": "Enrollment token issued",
      "device.enroll_request": "Enrollment requested",
      "device.enroll_approve": "Enrollment approved",
      "device.enroll_reject": "Enrollment rejected",
      "device.revoke": "Device revoked",
      "device.refresh": "Status refresh requested",
      "directory.connector_set": "Directory connector set",
      "policy.set": "Policy set",
      "policy.clear": "Policy cleared",
      "maintenance.window_set": "Maintenance window set",
      "maintenance.window_clear": "Maintenance window cleared",
      "alert.acknowledge": "Alert acknowledged",
      "alert.recipients_set": "Alert recipients changed",
      "alert.channel_add": "Alert channel added",
      "alert.channel_remove": "Alert channel removed",
      "alert.channel_test": "Alert channel tested",
      "remote.request": "Remote control requested",
      "remote.grant_issued": "Remote grant issued",
      "remote.grant_prepare": "Remote grant prepared",
      "remote.grant_delivery": "Remote grant delivered",
      "remote.consent": "Local decision on remote control",
      "remote.media": "Picture connection",
      "remote.session_end": "Remote control ended",
      "remote.transfer": "Transfer in remote support",
      "remote.chat": "Message in remote support",
      "remote.sessions_read": "Sessions queried",
      "remote.unattended_policy_set": "Unattended access policy set",
      "package.add": "Installer package uploaded",
      "package.archive": "Installer package archived",
      "patches.approve": "Update approved",
      "patches.withdraw": "Update approval withdrawn",
      "patches.install": "Update installation",
      "patches.end": "Update result",
      "restart.request": "Restart requested",
      "restart.granted": "Restart granted",
      "restart.postpone": "Restart postponed",
      "restart.end": "Restart result",
      "script.create": "Script created",
      "script.version_add": "New script version",
      "script.change": "Script changed",
      "script.archive": "Script archived",
      "script.job_create": "Script scheduled",
      "script.job_cancel": "Schedule stopped",
      "script.run_request": "Script run requested",
      "script.run_granted": "Script run granted",
      "script.run_end": "Script result",
      "remediation.create": "Automatic remediation added",
      "remediation.change": "Automatic remediation changed",
      "terminal.open": "Terminal opened",
      "terminal.stop": "Terminal stopped",
      "terminal.end": "Terminal ended",
      "tools.open": "Background tools opened",
      "tools.end": "Background tools closed",
      "files.download": "File downloaded from the device",
      "files.upload": "File uploaded to the device",
      "files.change": "File operation on the device",
      "process.end": "Process ended",
      "service.change": "Service state changed",
      "domain.check": "Domain preflight check",
      "domain.join_request": "Domain join requested",
      "domain.join_grant": "Domain join granted",
      "domain.join_end": "Domain join result",
      "domain.join_verify": "Domain membership confirmed",
      "emergency.stop": "Emergency stop started",
      "emergency.lift": "Emergency stop lifted",
      "server.restore": "Server restored from a backup",
    },
  },
};
