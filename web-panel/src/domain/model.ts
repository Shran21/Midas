export type ItemState = "ok" | "warning" | "failed";
export type CheckItem = {
  id: string;
  state: ItemState;
  code: string;
  detail: string;
};
export type JoinCheck = {
  id: string;
  customer: string;
  device: string;
  operator: string | null;
  domain: string;
  unit: string;
  name: string;
  current_name: string;
  ready: boolean;
  items: CheckItem[];
  created_at: number;
};
export type Join = {
  id: string;
  operator: string;
  connector: string;
  domain: string;
  unit: string;
  name: string;
  status:
    | "requested"
    | "provisioning"
    | "provisioned"
    | "delivered"
    | "applied"
    | "uncertain"
    | "joined"
    | "failed"
    | "expired"
    | "cancelled";
  reason: string | null;
  /** The Windows error of a failed step. */
  error: number | null;
  created_at: number;
  kept_until: number | null;
  /** When the device was first seen again after its restart. */
  returned_at: number | null;
  finished_at: number | null;
};
export type JoinPlan = {
  domain: string;
  connector: string;
  bases: string[];
  target_ready: boolean;
  connector_ready: boolean;
  connector_creates: boolean;
  last: JoinCheck | null;
  join: Join | null;
};

/** A computer name Windows and Active Directory both take, as the server checks it. */
export const COMPUTER_NAME = "(?!-)(?![0-9]+$)[A-Za-z0-9\\-]{1,15}(?<!-)";

export function validName(name: string) {
  return new RegExp(`^(?:${COMPUTER_NAME})$`, "v").test(name);
}

/** A first suggestion from the device's name in MIDAS; empty when it does not fit. */
export function suggestedName(name: string) {
  return validName(name) ? name : "";
}

/** Seconds a check stays good enough to start from, as the server counts them. */
export const CHECK_SECONDS = 900;

/** Whether a join is under way, so another one cannot start. */
export function open(join: Join | null) {
  return (
    join !== null &&
    [
      "requested",
      "provisioning",
      "provisioned",
      "delivered",
      "applied",
      "uncertain",
    ].includes(join.status)
  );
}

/** Whether the shown check can start a join now. */
export function startable(plan: JoinPlan, now: number) {
  return (
    plan.last !== null &&
    plan.last.ready &&
    now - plan.last.created_at < CHECK_SECONDS &&
    plan.connector_creates &&
    !open(plan.join)
  );
}

/** An account of the name is already in the unit. */
export function takesOver(check: JoinCheck) {
  return check.items.some(
    (item) => item.id === "account" && item.code === "exists",
  );
}

/** `OU=Laptops,OU=Workstations,DC=corp,DC=example` as `Workstations / Laptops`. */
export function unitLabel(unit: string) {
  const names = unit
    .split(",")
    .map((part) => part.trim())
    .filter((part) => !/^dc=/i.test(part))
    .map((part) => part.slice(part.indexOf("=") + 1));
  return names.length > 0 ? names.reverse().join(" / ") : unit;
}

/** The lines of a text field without the empty ones. */
export function lines(text: string) {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");
}
