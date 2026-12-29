export type Level = "tenant" | "site" | "group";
export type WindowSpec = {
  /** One bit for each day it opens on, Monday first. */
  days: number;
  start_minute: number;
  duration_minutes: number;
  zone: string;
};
export type WindowScope = {
  level: Level;
  id: string;
  name: string;
} & { [Key in keyof WindowSpec]: WindowSpec[Key] | null };
export type DeviceMaintenance = {
  required: boolean;
  window:
    | (WindowSpec & {
        level: Level;
        name: string;
        open: boolean;
        opens_at: number;
        closes_at: number;
      })
    | null;
};

export const DURATIONS = [30, 60, 120, 180, 240, 360, 480, 720, 1440];

export function ownWindow(scope: WindowScope): WindowSpec | null {
  const { days, start_minute, duration_minutes, zone } = scope;
  return days === null ||
    start_minute === null ||
    duration_minutes === null ||
    zone === null
    ? null
    : { days, start_minute, duration_minutes, zone };
}

/** Minutes from midnight as the time field shows them. */
export function clock(minutes: number) {
  const part = (value: number) => String(value).padStart(2, "0");
  return `${part(Math.floor(minutes / 60))}:${part(minutes % 60)}`;
}

export function minutes(clock: string) {
  const match = /^([01]\d|2[0-3]):([0-5]\d)$/.exec(clock);
  return match ? Number(match[1]) * 60 + Number(match[2]) : null;
}

export function opensOn(days: number, day: number) {
  return (days & (1 << day)) !== 0;
}

export function toggled(days: number, day: number) {
  return days ^ (1 << day);
}

/** Short names of the days, Monday first. */
export function dayNames(language: "hu" | "en") {
  const format = new Intl.DateTimeFormat(language, {
    weekday: "short",
    timeZone: "UTC",
  });
  // 1 January 2024 was a Monday.
  return Array.from({ length: 7 }, (_, day) =>
    format.format(new Date(Date.UTC(2024, 0, day + 1))),
  );
}
