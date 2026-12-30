export type Channel = {
  id: string;
  kind: "teams" | "slack";
  label: string;
  host: string;
  created_at: number;
  last_test_at: number | null;
  last_test_ok: boolean | null;
  last_error: string | null;
};

export type NewChannel = { kind: Channel["kind"]; label: string; url: string };

export const MOST_RECIPIENTS = 20;
export const MOST_CHANNELS = 10;

/** One address a line, or separated by commas; nothing when one of them cannot be an address. */
export function addresses(text: string): string[] | null {
  const list = [...new Set(text.split(/[\s,;]+/).filter(Boolean))].sort();
  const valid = list.every((one) => /^[^@]+@[^@]+\.[^@.]+$/.test(one));
  return valid && list.length <= MOST_RECIPIENTS ? list : null;
}

/** The server takes only the providers' own hosts; this says so before anything is sent. */
export function accepted(kind: Channel["kind"], url: string): boolean {
  let address: URL;
  try {
    address = new URL(url.trim());
  } catch {
    return false;
  }
  if (address.protocol !== "https:" || address.port !== "") return false;
  if (address.username || address.password) return false;
  if (kind === "slack") return address.hostname === "hooks.slack.com";
  return [
    ".webhook.office.com",
    ".logic.azure.com",
    ".environment.api.powerplatform.com",
  ].some((suffix) => address.hostname.endsWith(suffix));
}
