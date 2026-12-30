export type Account = {
  id: string;
  login: string;
  display_name: string;
  enabled: boolean;
  platform_admin: boolean;
  passkeys: number;
  directory: boolean;
};

export type RecoveryCodes = {
  login: string;
  display_name: string;
  recovery_codes: string[];
};

export type Step = "disable" | "enable" | "promote" | "demote" | "recover";

/** What an administrator may do about an account; nothing about their own. */
export function steps(account: Account, self: string): Step[] {
  if (account.id === self) return [];
  if (!account.enabled) return ["enable"];
  // The directory decides how its accounts sign in.
  const list: Step[] = account.directory ? [] : ["recover"];
  return [...list, account.platform_admin ? "demote" : "promote", "disable"];
}

export function changed(account: Account, step: Step) {
  const { enabled, platform_admin } = account;
  if (step === "disable") return { enabled: false, platform_admin: false };
  if (step === "enable") return { enabled: true, platform_admin };
  if (step === "promote") return { enabled, platform_admin: true };
  return { enabled, platform_admin: false };
}
