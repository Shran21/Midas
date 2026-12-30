export type AuditRecord = {
  sequence: number;
  occurred_at: number;
  tenant_id: string | null;
  action: string;
  outcome: "success" | "denied" | "failure";
  actor_operator_id: string | null;
  actor_session_id: string | null;
  subject_operator_id: string | null;
  device_id: string | null;
  source: string | null;
  details: Record<string, unknown>;
  hash: string;
};

export type AuditPage = {
  records: AuditRecord[];
  operators: Record<string, string>;
  devices: Record<string, string>;
};

export type AuditCopy = {
  sink: "folder" | "https" | "mail";
  number: number | null;
  delivered_at: number | null;
  waiting: number;
  error: string | null;
};

export type AuditState = {
  length: number;
  first_invalid: number | null;
  checkpoint: {
    number: number;
    created_at: number;
    length: number;
    matches: boolean;
  } | null;
  copies: AuditCopy[];
};

export type AuditFilter = {
  action: string;
  outcome: string;
  from: string;
  to: string;
};

export const emptyFilter: AuditFilter = {
  action: "",
  outcome: "",
  from: "",
  to: "",
};

export const PAGE = 50;

export type AuditQuery = {
  limit: number;
  action?: string;
  outcome?: string;
  since?: number;
  until?: number;
  before?: number;
};

/** Whole local days, the last one included. */
export function auditQuery(filter: AuditFilter, before: number | null) {
  const query: AuditQuery = { limit: PAGE };
  if (filter.action) query.action = filter.action;
  if (filter.outcome) query.outcome = filter.outcome;
  const day = (text: string, add: number) => {
    const [year, month, date] = text.split("-").map(Number);
    if (!year || !month || !date) return undefined;
    return Math.floor(new Date(year, month - 1, date + add).getTime() / 1000);
  };
  const since = day(filter.from, 0);
  const until = day(filter.to, 1);
  if (since !== undefined) query.since = since;
  if (until !== undefined) query.until = until;
  if (before !== null) query.before = before;
  return query;
}

export type Verdict = "broken" | "contradicted" | "local" | "late" | "covered";

/** What the server can say about its own log; only copies kept elsewhere prove it. */
export function verdict(state: AuditState): Verdict {
  if (state.first_invalid !== null) return "broken";
  if (state.checkpoint && !state.checkpoint.matches) return "contradicted";
  if (state.copies.length === 0) return "local";
  return state.copies.some((copy) => copy.waiting > 0) ? "late" : "covered";
}

/** Details as short readable pairs, nested values included. */
export function pairs(
  details: Record<string, unknown>,
  yes: string,
  no: string,
  prefix = "",
): [string, string][] {
  return Object.entries(details).flatMap(([key, value]): [string, string][] => {
    const name = prefix + key;
    if (value === null || value === undefined) return [];
    if (typeof value === "boolean") return [[name, value ? yes : no]];
    if (Array.isArray(value))
      return value.length === 0
        ? []
        : [
            [
              name,
              value
                .map((item) =>
                  typeof item === "object"
                    ? JSON.stringify(item)
                    : String(item),
                )
                .join(", "),
            ],
          ];
    if (typeof value === "object")
      return pairs(value as Record<string, unknown>, yes, no, `${name}.`);
    return [[name, String(value)]];
  });
}
