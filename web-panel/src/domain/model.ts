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
export type JoinPlan = {
  domain: string;
  connector: string;
  bases: string[];
  target_ready: boolean;
  connector_ready: boolean;
  last: JoinCheck | null;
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
