export type RecordingPart = {
  after_ms: number;
  length_ms: number | null;
  width: number;
  height: number;
  bytes: number;
};

export type Recording = {
  id: string;
  device_id: string;
  device_name: string;
  operator_name: string | null;
  started_at: number;
  kept_at: number | null;
  complete: boolean;
  expires_at: number;
  parts: RecordingPart[];
};

/** Minutes and seconds, with hours only when there are any. */
export function clock(milliseconds: number) {
  const seconds = Math.floor(milliseconds / 1000);
  const two = (value: number) => String(value).padStart(2, "0");
  const rest = `${two(Math.floor(seconds / 60) % 60)}:${two(seconds % 60)}`;
  return seconds >= 3600 ? `${Math.floor(seconds / 3600)}:${rest}` : rest;
}

/** Whether there is something to watch, and if not, why. */
export function condition(recording: Recording) {
  if (recording.kept_at === null) return "waiting" as const;
  return recording.parts.some((part) => part.bytes > 0)
    ? ("ready" as const)
    : ("empty" as const);
}
