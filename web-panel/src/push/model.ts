export type Subscription = {
  id: string;
  digest: string;
  label: string;
  severity: "warning" | "critical";
  details: boolean;
  created_at: number;
  last_error: string | null;
};
export type Subscriptions = { key: string; subscriptions: Subscription[] };
export type NewSubscription = {
  endpoint: string;
  p256dh: string;
  auth: string;
  label: string;
  language: "hu" | "en";
  severity: Subscription["severity"];
  details: boolean;
};

export type Ability = "ready" | "install" | "blocked" | "unsupported";

/** Whether this browser can show alerts now, and what is missing if not. */
export function ability(about: {
  push: boolean;
  permission: NotificationPermission | null;
  agent: string;
  touch: number;
  installed: boolean;
}): Ability {
  // iPads call themselves Macs; no Mac has a touch screen.
  const apple =
    /iPhone|iPad|iPod/.test(about.agent) ||
    (/Macintosh/.test(about.agent) && about.touch > 1);
  // On an iPhone only an app on the Home Screen can get messages.
  if (apple && !about.installed) return "install";
  if (!about.push) return "unsupported";
  return about.permission === "denied" ? "blocked" : "ready";
}

/** A name by which its owner knows the browser again. */
export function browserName(agent: string) {
  const system =
    [
      ["iPhone", /iPhone/],
      ["iPad", /iPad/],
      ["Android", /Android/],
      ["Windows", /Windows/],
      ["Mac", /Macintosh/],
      ["Linux", /Linux/],
    ].find(([, sign]) => (sign as RegExp).test(agent))?.[0] ?? "";
  const browser =
    [
      ["Edge", /Edg/],
      ["Firefox", /Firefox|FxiOS/],
      ["Samsung Internet", /SamsungBrowser/],
      ["Chrome", /Chrome|CriOS/],
      ["Safari", /Safari/],
    ].find(([, sign]) => (sign as RegExp).test(agent))?.[0] ?? "";
  return [browser, system].filter(Boolean).join(" · ") || "MIDAS";
}

export function fromBase64Url(text: string) {
  const plain = atob(text.replace(/-/g, "+").replace(/_/g, "/"));
  return Uint8Array.from(plain, (letter) => letter.charCodeAt(0));
}

/** The entry's name for this browser's address, as the server makes it. */
export async function digestOf(endpoint: string) {
  const hash = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(endpoint),
  );
  return Array.from(new Uint8Array(hash), (byte) =>
    byte.toString(16).padStart(2, "0"),
  ).join("");
}

/** The customer whose alerts a tapped message is about. */
export function alertsOf(hash: string) {
  return /^#alerts=([0-9a-f-]{36})$/.exec(hash)?.[1] ?? null;
}
