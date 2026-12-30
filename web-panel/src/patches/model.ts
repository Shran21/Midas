/** Windows itself, an application of the machine or of its user, a Linux package, or an
 * installer from the customer's library. */
export type Kind = "windows" | "machine" | "user" | "linux" | "package";
export type Source = {
  kind: Kind;
  access: string;
  code: number;
  searched_at: number | null;
};
export type Missing = {
  update_id: string;
  revision: number;
  title: string;
  articles: string[];
  severity: string;
  bytes: number;
  restart: "unknown" | "never" | "possible" | "always";
  terms: boolean;
  interactive: boolean;
  devices: number;
  approved: boolean;
  kind: Kind;
  package: string;
  installed: string;
  version: string;
};
export type ApprovalLevel = "tenant" | "group";
export type Approval = {
  update_id: string;
  revision: number;
  title: string;
  level: ApprovalLevel;
  scope_id: string;
  scope: string | null;
  restart: boolean;
  operator: string;
  approved_at: number;
};
export type Overview = {
  missing: Missing[];
  approvals: Approval[];
  groups: { id: string; name: string }[];
  devices: number;
  unavailable: { kind: Kind; access: string; devices: number }[];
};
export type PatchStatus =
  | "waiting"
  | "pending"
  | "installing"
  | "restart"
  | "verifying"
  | "done"
  | "failed"
  | "refused"
  | "cancelled";
export type PatchRun = {
  id: string;
  status: PatchStatus;
  reason: string | null;
  items: { id: string; revision: number; title: string; kind: Kind }[];
  results: { id: string; revision: number; outcome: string; code: number }[];
  error: number | null;
  created_at: number;
  finished_at: number | null;
};
export type DevicePatches = {
  sources: Source[];
  missing: Missing[];
  runs: PatchRun[];
};

type Exact = { update_id: string; revision: number };

/** An update is one exact revision; a new revision needs its own approval. */
export function key(update: Exact) {
  return `${update.update_id}.${update.revision}`;
}

export function approvalsOf(update: Exact, approvals: Approval[]) {
  return approvals.filter((approval) => key(approval) === key(update));
}

/** Packages belong together, so those without any approval can be approved at once. */
export function openPackages(missing: Missing[]) {
  return missing.filter(
    (update) => update.kind === "linux" && !update.approved,
  );
}

/** Whether it can be installed with nobody at the device. */
export function unattended(update: Pick<Missing, "terms" | "interactive">) {
  return !update.terms && !update.interactive;
}

/** What an unsuccessful update ended with: installers have exit codes, Windows its errors. */
export function ending(kind: Kind, outcome: string, code: number) {
  if (kind === "package" && outcome !== "signature")
    return outcome === "installed" && code === 0 ? null : String(code);
  return code === 0 || outcome === "installed" ? null : hex(code);
}

/** A system error as Windows documents it. */
export function hex(code: number) {
  return `0x${(code >>> 0).toString(16).toUpperCase().padStart(8, "0")}`;
}

export function size(bytes: number, language: "hu" | "en") {
  if (bytes <= 0) return null;
  const megabytes = bytes / 1_048_576;
  const [value, unit] =
    megabytes >= 1024 ? [megabytes / 1024, "GB"] : [megabytes, "MB"];
  const digits = { maximumFractionDigits: value < 10 ? 1 : 0 };
  return `${new Intl.NumberFormat(language, digits).format(Math.max(value, 0.1))} ${unit}`;
}
