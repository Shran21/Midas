import type { PolicyValue } from "../releases/model";

export const KEYS = [
  "retention.output_days",
  "retention.history_days",
  "recording.days",
] as const;
export type Key = (typeof KEYS)[number];

export type Policies = {
  settings: {
    key: string;
    minimum: number;
    maximum: number;
    default: number;
  }[];
  values: PolicyValue[];
};

export type Limit = {
  key: Key;
  minimum: number;
  maximum: number;
  value: number;
};

/** What holds for the customer now; the default where nothing was set. */
export function limitsOf(policies: Policies): Limit[] {
  return KEYS.flatMap((key) => {
    const setting = policies.settings.find((one) => one.key === key);
    if (!setting) return [];
    const own = policies.values.find(
      (one) => one.key === key && one.level === "tenant",
    );
    const { minimum, maximum } = setting;
    return [{ key, minimum, maximum, value: own?.value ?? setting.default }];
  });
}

export function parseDays(text: string, limit: Limit) {
  if (!/^\d{1,5}$/.test(text.trim())) return null;
  const days = Number(text);
  return days >= limit.minimum && days <= limit.maximum ? days : null;
}
