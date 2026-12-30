export type Backup = {
  configured_at: number;
  attempted_at: number | null;
  succeeded_at: number | null;
  bytes: number | null;
  error: string | null;
  overdue: boolean;
  /** Revoked devices that are not noted beside the backups yet. */
  notes_owed: number;
  notes_error: string | null;
};

export type BackupState = { backup: Backup | null };

export type Trouble = "failed" | "overdue" | "notes";

/** What needs somebody's attention, the most pressing first. */
export function troubles(backup: Backup): Trouble[] {
  const found: Trouble[] = [];
  if (backup.error !== null) found.push("failed");
  if (backup.overdue) found.push("overdue");
  if (backup.notes_owed > 0 || backup.notes_error !== null) found.push("notes");
  return found;
}
