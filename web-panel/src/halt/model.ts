export type Stop = {
  reason: string;
  started_by: string | null;
  started_at: number;
};

export type Stops = { tenant: Stop | null; platform: Stop | null };

/** What a new stop ended. */
export type Ended = {
  remote: number;
  terminals: number;
  scripts: number;
  restarts: number;
  joins: number;
};

export function validReason(text: string) {
  const length = [...text.trim()].length;
  return length >= 3 && length <= 500;
}

/** What ended, the empty kinds left out. */
export function endedList(
  ended: Ended,
  words: Record<keyof Ended, (count: number) => string>,
) {
  return (Object.keys(words) as (keyof Ended)[])
    .filter((kind) => ended[kind] > 0)
    .map((kind) => words[kind](ended[kind]))
    .join(", ");
}
