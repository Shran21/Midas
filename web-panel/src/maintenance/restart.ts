export type RestartStatus =
  | "waiting"
  | "warning"
  | "restarting"
  | "returned"
  | "failed"
  | "refused"
  | "cancelled"
  | "expired";
export type RestartView = {
  id: string;
  operator: string;
  warning_seconds: number;
  postponements: number;
  postponed: number;
  outside_window: boolean;
  status: RestartStatus;
  reason: string | null;
  not_before: number;
  expires_at: number;
  created_at: number;
  finished_at: number | null;
};
export type NewRestart = {
  confirm: string;
  warning_seconds: number;
  postponements: number;
  outside_window: boolean;
  wait_seconds: number;
};

export const NOTICES = [60, 300, 900, 1800, 3600];
export const WAITS = [3_600, 14_400, 86_400, 259_200, 604_800];

/** Whether the restart is still ahead or under way; a device has at most one such. */
export function openRestart(status: RestartStatus) {
  return ["waiting", "warning", "restarting"].includes(status);
}

/** Whether it can still be withdrawn: not once the system is asked to restart. */
export function withdrawable(status: RestartStatus) {
  return status === "waiting" || status === "warning";
}
