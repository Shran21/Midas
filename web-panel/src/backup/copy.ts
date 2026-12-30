import type { Language } from "../i18n";

type BackupCopy = {
  title: string;
  hint: string;
  none: string;
  last: (when: string, size: string) => string;
  first: string;
  failed: (when: string, error: string) => string;
  overdue: string;
  notes: (count: number, reason: string) => string;
  reasons: Record<string, string>;
};

export const backupCopy: Record<Language, BackupCopy> = {
  hu: {
    title: "Mentés",
    hint: "Naponta egy titkosított mentés készül a szerverről egy másik gépre. Visszaállítani csak a szerveren kívül őrzött helyreállító kulccsal lehet.",
    none: "Nincs beállítva mentés: ha ez a gép elvész, minden elvész vele. A setup.toml [backup] szakaszában állítható be.",
    last: (when, size) => `Az utolsó mentés: ${when} · ${size}`,
    first: "Még nem készült mentés.",
    failed: (when, error) =>
      `A legutóbbi mentés nem sikerült (${when}): ${error}`,
    overdue: "Több mint egy napja nem készült új mentés.",
    notes: (count, reason) =>
      count > 0
        ? `${count} visszavont eszköz még nincs feljegyezve a mentések mellé (${reason}). Egy visszaállítás ezeket újra beengedné.`
        : `Az eszközök visszavonását nem lehet feljegyezni a mentések mellé (${reason}). Egy visszaállítás a később visszavontakat újra beengedné.`,
    reasons: {
      missing_folder: "a mappa nem érhető el",
      denied: "a szerver fiókja nem írhat a mappába",
      timeout: "a mappa nem válaszol",
      write: "az írás nem sikerült",
      waiting: "folyamatban",
    },
  },
  en: {
    title: "Backup",
    hint: "An encrypted backup of the server goes to another machine every day. It can be restored only with the recovery key kept outside this server.",
    none: "No backup is set up: if this machine is lost, everything is lost with it. Set one up in the [backup] part of setup.toml.",
    last: (when, size) => `Last backup: ${when} · ${size}`,
    first: "There is no backup yet.",
    failed: (when, error) => `The latest backup failed (${when}): ${error}`,
    overdue: "There has been no new backup for more than a day.",
    notes: (count, reason) =>
      count > 0
        ? `${count} revoked devices are not noted beside the backups yet (${reason}). A restoration would let them in again.`
        : `Revoked devices cannot be noted beside the backups (${reason}). A restoration would let those revoked later in again.`,
    reasons: {
      missing_folder: "the folder is not available",
      denied: "the server's account may not write into the folder",
      timeout: "the folder does not answer",
      write: "writing failed",
      waiting: "under way",
    },
  },
};
