export type Schedule = {
  id: string;
  every: "week" | "month";
  zone: string;
  language: "hu" | "en";
  recipients: string[];
  next_at: number;
};
export type Delivery = {
  period_from: string;
  days: number;
  recipient: string;
  status: "pending" | "sent" | "failed";
  created_at: number;
};
export type Schedules = { schedules: Schedule[]; deliveries: Delivery[] };
export type NewSchedule = {
  every: Schedule["every"];
  zone: string;
  language: Schedule["language"];
  recipients: string[];
};
export type ReportRequest = {
  from: string;
  days: number;
  zone: string;
  language: Schedule["language"];
  format: "pdf" | "csv";
};

/** The longest time the server keeps every figure for. */
export const MOST_DAYS = 92;
const DAY = 86_400_000;

const written = (time: number) => new Date(time).toISOString().slice(0, 10);

/** The whole month before the one of `today`, as its first and last day. */
export function lastMonth(today: string) {
  const [year = 0, month = 1] = today.split("-").map(Number);
  return {
    from: written(Date.UTC(year, month - 2, 1)),
    until: written(Date.UTC(year, month - 1, 0)),
  };
}

/** How many days both ends cover together; nothing when no report can be made of them. */
export function daysOf(from: string, until: string) {
  const [start, end] = [from, until].map((day) =>
    /^\d{4}-\d{2}-\d{2}$/.test(day) ? Date.parse(`${day}T00:00:00Z`) : NaN,
  ) as [number, number];
  const days = Math.round((end - start) / DAY) + 1;
  return days >= 1 && days <= MOST_DAYS ? days : null;
}

/** Addresses in any usual separation; nothing when one of them cannot be right. */
export function recipientsOf(text: string) {
  const found = text.split(/[\s,;]+/).filter(Boolean);
  const good = found.every((one) => /^[^@\s]+@[^@\s]+\.[^@\s.]+$/.test(one));
  return good && found.length >= 1 && found.length <= 10 ? found : null;
}
