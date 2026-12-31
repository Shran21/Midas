import type { AuditPage, AuditQuery, AuditState } from "./audit/model";
import type { BackupState } from "./backup/model";
import type {
  DirectoryGroups,
  NewProvider,
  Provider,
} from "./directories/model";
import type { JoinPlan } from "./domain/model";
import type { Ended, Stops } from "./halt/model";
import type {
  DeviceMaintenance,
  Level,
  WindowScope,
  WindowSpec,
} from "./maintenance/model";
import type { NewRestart, RestartView } from "./maintenance/restart";
import type { Channel, NewChannel } from "./notifications/model";
import type { Account, RecoveryCodes } from "./operators/model";
import type { NewPackage, PackageView } from "./packages/model";
import type { Approval, DevicePatches, Overview } from "./patches/model";
import type { NewSubscription, Subscriptions } from "./push/model";
import type { Recording } from "./recordings/model";
import type {
  Overview as AgentReleases,
  PolicyValue,
  Stage as ReleaseStage,
  Signed,
} from "./releases/model";
import type { Transfer } from "./remote/model";
import type { NewSchedule, ReportRequest, Schedules } from "./reports/model";
import type { Policies } from "./retention/model";
import type {
  JobView,
  NewJob,
  Runnable,
  RunSummary,
  RunView,
  ScriptSummary,
  ScriptView,
  VersionSpec,
  VersionView,
} from "./scripts/model";
import type { NewRemediation, Remediation } from "./scripts/remediation";
import type { TerminalView } from "./terminal/connection";

export type Method =
  | "passkey"
  | "password_totp"
  | "recovery_code"
  | "directory"
  | "oidc";
export type Session = {
  id: string;
  operator_id: string;
  authentication_method: Method;
  authenticated_at: number;
  created_at: number;
  last_seen_at: number;
  expires_at: number;
};
export type SignedIn = {
  session: Session;
  csrf_token: string;
  operator: { login: string; display_name: string; platform_admin: boolean };
};
export type Scope =
  | { kind: "tenant" }
  | { kind: "site" | "group" | "device"; id: string };
export type Site = { id: string; name: string };
export type Role = {
  id: string;
  name: string;
  builtin: boolean;
  allows: string[];
  denies: string[];
};
export type Member = {
  operator_id: string;
  login: string;
  display_name: string;
  enabled: boolean;
  assignments: {
    id: string;
    role_id: string;
    role_name: string;
    scope: Scope;
  }[];
  overrides: {
    id: string;
    permission: string;
    effect: "allow" | "deny";
    scope: Scope;
  }[];
};
export type CreatedOperator = {
  id: string;
  login: string;
  display_name: string;
  recovery_codes: string[];
};
export type Tenant = { id: string; name: string };
export type TenantContext = Tenant & {
  capabilities: string[];
  tenant_wide: string[];
  fresh_passkey: string[];
};
export type Named = { id: string; name: string };
export type HealthState = "ok" | "warning" | "critical" | "unavailable";
export type DeviceSummary = {
  id: string;
  name: string;
  kind: "workstation" | "server";
  platform: "windows" | "linux";
  enrollment: "active" | "revoked";
  /** Only there while its user runs the program for support without installation. */
  quick: boolean;
  /** Whether the customer allows recordings. */
  recording: boolean;
  site: Named | null;
  groups: Named[];
  online: boolean;
  last_seen_at: number | null;
  decided_at: number | null;
  os: string | null;
  capabilities: string[];
  health: HealthState | null;
  health_reported_at: number | null;
  inventory_reconciled_at: number | null;
  restart_pending: boolean;
  open_alerts: number;
  critical_alerts: number;
  metrics: {
    at: number;
    cpu_permille: number;
    memory_used: number;
    memory_total: number;
    disk_used: number;
    disk_total: number;
  } | null;
  permissions: string[];
};
export type HealthCheck = {
  id: string;
  state: HealthState;
  code: string;
  summary: string;
  subjects: string[];
  changed_at: number;
};
export type HealthView = {
  capabilities: string[];
  reported_at: number | null;
  checks: HealthCheck[];
};
export type InventoryView = {
  reconciled_at: number | null;
  items: { kind: string; key: string; value: string; updated_at: number }[];
};
export type MaintenanceWindow = { starts_at: number; ends_at: number };
export type SessionSelection = {
  connection_id: string;
  os_session_id: string;
  generation: string;
};
export type RemoteSession = {
  selection: SessionSelection;
  presence: "occupied" | "vacant" | "unknown";
  account: string;
  station: string;
  console: boolean;
  locked: boolean | null;
};
export type RemoteSessions = {
  connection_id: string;
  sessions: RemoteSession[];
};
export type DeviceUnattendedSpec = {
  enabled: boolean;
  maintenance_window: MaintenanceWindow | null;
};
export type DeviceUnattendedPolicy = DeviceUnattendedSpec & {
  tenant_enabled: boolean;
  within_maintenance_window: boolean;
  reboot_confirmation_required: boolean;
  reconnect_verification_required: boolean;
};
export type EffectiveSetting = {
  key: string;
  value: number;
  default: number;
  source: {
    level: "default" | "tenant" | "site" | "group";
    id: string | null;
    name: string | null;
  };
};
export type Sample = {
  at: number;
  cpu_permille: number;
  memory_used: number;
  memory_total: number;
  disk_used: number;
  disk_total: number;
  net_rx: number;
  net_tx: number;
};
export type MetricsView = {
  recent: Sample[];
  hourly: {
    hour: number;
    cpu_avg_permille: number;
    cpu_max_permille: number;
    memory_used_avg: number;
    memory_total: number;
    disk_used_max: number;
    disk_total: number;
  }[];
};
export type AlertRun = Pick<RunSummary, "status" | "reason" | "exit_code"> & {
  id: string;
  script: string;
  version: number;
  created_at: number;
};
export type AlertView = {
  id: string;
  device_id: string;
  device_name: string;
  kind: string;
  severity: "warning" | "critical";
  summary: string;
  opened_at: number;
  last_seen_at: number;
  occurrences: number;
  resolved_at: number | null;
  acknowledged_at: number | null;
  acknowledged_by: string | null;
  notifications_sent: number;
  notifications_pending: number;
  notifications_failed: number;
  /** The scripts that answered it, newest first. */
  runs: AlertRun[];
};
export type Group = { id: string; name: string; priority: number };
export type PendingDevice = {
  id: string;
  name: string;
  platform: "windows" | "linux";
  kind: "workstation" | "server";
  site_id: string | null;
  requested_at: number;
};
export type Decision = {
  id: string;
  name: string;
  platform: "windows" | "linux";
  kind: "workstation" | "server";
  site_id: string | null;
  enrollment: "active" | "rejected" | "revoked";
  requested_at: number | null;
  decided_at: number | null;
  decided_by: string | null;
};
export type TokenSpec = {
  site_id: string | null;
  platform: "windows" | "linux";
  kind: "workstation" | "server";
  preapproved: boolean;
  lifetime_hours: number;
  uses: number;
};
export type CreatedToken = { id: string; token: string; expires_at: number };
export type ConnectorView = {
  device_id: string;
  domain: string;
  url: string;
  base_dns: string[];
  revision: number;
  last_check: {
    at: number;
    revision: number;
    ok: boolean;
    objects: number;
    error: string | null;
  } | null;
};
export type DiscoveredComputer = {
  domain: string;
  object_guid: string;
  name: string;
  dns_host_name: string;
  distinguished_name: string;
  operating_system: string;
  operating_system_version: string;
  last_logon_at: number | null;
  disabled: boolean;
  first_seen_at: number;
  last_seen_at: number;
  removed_at: number | null;
  status: "candidate" | "managed" | "conflict";
  devices: Named[];
  name_matches: Named[];
};

export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
  ) {
    super(code);
  }
}

type ApprovalKey = Pick<
  Approval,
  "update_id" | "revision" | "level" | "scope_id"
>;

function approvalPath(tenant: string, approval: ApprovalKey) {
  const { update_id, revision, level, scope_id } = approval;
  return `/api/tenants/${tenant}/patches/${update_id}/${revision}/${level}/${scope_id}`;
}

async function request<T>(
  path: string,
  init: {
    method?: string;
    body?: unknown;
    csrf?: string;
    signal?: AbortSignal;
  } = {},
): Promise<T> {
  const headers: Record<string, string> = {};
  const file = init.body instanceof Blob;
  if (init.body !== undefined)
    headers["content-type"] = file
      ? "application/octet-stream"
      : "application/json";
  if (init.csrf) headers["x-csrf-token"] = init.csrf;
  let response: Response;
  try {
    response = await fetch(path, {
      method: init.method ?? "GET",
      headers,
      body:
        init.body === undefined || init.body instanceof Blob
          ? init.body
          : JSON.stringify(init.body),
      credentials: "same-origin",
      cache: "no-store",
      signal: init.signal,
    });
  } catch {
    throw new ApiError(0, "network");
  }
  if (response.status === 204) return undefined as T;
  const kind = response.headers.get("content-type") ?? "";
  if (response.ok && /^(video\/mp4|application\/pdf|text\/csv)/.test(kind))
    return (await response.blob().catch(() => {
      throw new ApiError(0, "network");
    })) as T;
  const body: unknown = await response.json().catch(() => null);
  if (response.ok && (typeof body !== "object" || body === null))
    throw new ApiError(502, "unexpected");
  if (!response.ok) {
    const code =
      typeof body === "object" &&
      body !== null &&
      "error" in body &&
      typeof body.error === "string"
        ? body.error
        : "unexpected";
    throw new ApiError(response.status, code);
  }
  return body as T;
}

export const api = {
  session: () => request<SignedIn>("/api/session"),
  password: (login: string, password: string, code: string) =>
    request<SignedIn>("/api/auth/password", {
      method: "POST",
      body: { login, password, code },
    }),
  directory: (login: string, password: string) =>
    request<SignedIn>("/api/auth/directory", {
      method: "POST",
      body: { login, password },
    }),
  /** Where the sign-in page of this login's directory is. */
  oidcStart: (login: string) =>
    request<{ url: string }>("/api/auth/oidc/start", {
      method: "POST",
      body: { login },
    }),
  oidcFinish: (state: string, code: string) =>
    request<SignedIn>("/api/auth/oidc/finish", {
      method: "POST",
      body: { state, code },
    }),
  providers: () => request<Provider[]>("/api/platform/providers"),
  addProvider: (provider: NewProvider, csrf: string) =>
    request<{ id: string }>("/api/platform/providers", {
      method: "POST",
      body: provider,
      csrf,
    }),
  renewProvider: (provider: string, secret: string, csrf: string) =>
    request<void>(
      `/api/platform/providers/${encodeURIComponent(provider)}/secret`,
      { method: "PUT", body: { client_secret: secret }, csrf },
    ),
  removeProvider: (provider: string, csrf: string) =>
    request<void>(`/api/platform/providers/${encodeURIComponent(provider)}`, {
      method: "DELETE",
      csrf,
    }),
  directoryGroups: (tenant: string) =>
    request<DirectoryGroups>(`${tenantPath(tenant)}/directory-groups`),
  mapGroup: (
    tenant: string,
    directory: string,
    group: string,
    role: string,
    csrf: string,
  ) =>
    request<{ id: string }>(`${tenantPath(tenant)}/directory-groups`, {
      method: "POST",
      body: { directory, group, role, scope: { kind: "tenant" } },
      csrf,
    }),
  unmapGroup: (tenant: string, mapping: string, csrf: string) =>
    request<void>(
      `${tenantPath(tenant)}/directory-groups/${encodeURIComponent(mapping)}`,
      { method: "DELETE", csrf },
    ),
  pushSubscriptions: () => request<Subscriptions>("/api/account/push"),
  pushSubscribe: (subscription: NewSubscription, csrf: string) =>
    request<{ id: string }>("/api/account/push", {
      method: "POST",
      body: subscription,
      csrf,
    }),
  pushUnsubscribe: (subscription: string, csrf: string) =>
    request<void>(`/api/account/push/${encodeURIComponent(subscription)}`, {
      method: "DELETE",
      csrf,
    }),
  pushTest: (subscription: string, csrf: string) =>
    request<{ ok: boolean; error: string | null }>(
      `/api/account/push/${encodeURIComponent(subscription)}/test`,
      { method: "POST", csrf },
    ),
  recovery: (login: string, code: string) =>
    request<SignedIn>("/api/auth/recovery", {
      method: "POST",
      body: { login, code },
    }),
  passkey: async (login: string) => {
    const issued = await request<{
      id: string;
      options: { publicKey: Record<string, unknown> };
    }>("/api/auth/passkey/start", { method: "POST", body: { login } });
    const credential = await getCredential(issued.options.publicKey);
    return request<SignedIn>("/api/auth/passkey/finish", {
      method: "POST",
      body: { id: issued.id, response: credential },
    });
  },
  tenants: () => request<Tenant[]>("/api/tenants"),
  tenant: (id: string) =>
    request<TenantContext>(`/api/tenants/${encodeURIComponent(id)}`),
  sessions: () => request<Session[]>("/api/sessions"),
  revoke: (id: string, csrf: string) =>
    request<void>(`/api/sessions/${encodeURIComponent(id)}`, {
      method: "DELETE",
      csrf,
    }),
  roles: () => request<Role[]>("/api/roles"),
  members: (tenant: string) =>
    request<Member[]>(`/api/tenants/${encodeURIComponent(tenant)}/members`),
  sites: (tenant: string) =>
    request<Site[]>(`/api/tenants/${encodeURIComponent(tenant)}/sites`),
  createSite: (tenant: string, name: string, csrf: string) =>
    request<Site>(`/api/tenants/${encodeURIComponent(tenant)}/sites`, {
      method: "POST",
      body: { name },
      csrf,
    }),
  addMember: (tenant: string, login: string, csrf: string) =>
    request<{ id: string }>(
      `/api/tenants/${encodeURIComponent(tenant)}/members`,
      { method: "POST", body: { login }, csrf },
    ),
  setMember: (
    tenant: string,
    operator: string,
    enabled: boolean,
    csrf: string,
  ) =>
    request<void>(
      `/api/tenants/${encodeURIComponent(tenant)}/members/${encodeURIComponent(operator)}`,
      { method: "PUT", body: { enabled }, csrf },
    ),
  assign: (
    tenant: string,
    body: { operator: string; role: string; scope: Scope },
    csrf: string,
  ) =>
    request<{ id: string }>(
      `/api/tenants/${encodeURIComponent(tenant)}/assignments`,
      { method: "POST", body, csrf },
    ),
  unassign: (tenant: string, id: string, csrf: string) =>
    request<void>(
      `/api/tenants/${encodeURIComponent(tenant)}/assignments/${encodeURIComponent(id)}`,
      { method: "DELETE", csrf },
    ),
  override: (
    tenant: string,
    body: {
      operator: string;
      permission: string;
      effect: "allow" | "deny";
      scope: Scope;
    },
    csrf: string,
  ) =>
    request<{ id: string }>(
      `/api/tenants/${encodeURIComponent(tenant)}/overrides`,
      { method: "POST", body, csrf },
    ),
  removeOverride: (tenant: string, id: string, csrf: string) =>
    request<void>(
      `/api/tenants/${encodeURIComponent(tenant)}/overrides/${encodeURIComponent(id)}`,
      { method: "DELETE", csrf },
    ),
  createTenant: (name: string, csrf: string) =>
    request<Tenant>("/api/admin/tenants", {
      method: "POST",
      body: { name },
      csrf,
    }),
  createOperator: (login: string, display_name: string, csrf: string) =>
    request<CreatedOperator>("/api/admin/operators", {
      method: "POST",
      body: { login, display_name },
      csrf,
    }),
  setup: async (token: string, login: string, display_name: string) => {
    const issued = await request<{
      id: string;
      options: { publicKey: Record<string, unknown> };
    }>("/api/setup/start", {
      method: "POST",
      body: { token, login, display_name },
    });
    const response = await createCredential(issued.options.publicKey);
    return request<SignedIn>("/api/setup/finish", {
      method: "POST",
      body: { token, id: issued.id, response },
    });
  },
  addPasskey: async (csrf: string) => {
    const issued = await request<{
      id: string;
      options: { publicKey: Record<string, unknown> };
    }>("/api/account/passkeys/start", { method: "POST", body: {}, csrf });
    const response = await createCredential(issued.options.publicKey);
    return request<SignedIn>("/api/account/passkeys/finish", {
      method: "POST",
      body: { id: issued.id, response },
      csrf,
    });
  },
  logout: (csrf: string) =>
    request<void>("/api/session/logout", { method: "POST", csrf }),
  devices: (tenant: string) =>
    request<DeviceSummary[]>(`${tenantPath(tenant)}/devices`),
  device: (tenant: string, device: string) =>
    request<DeviceSummary>(devicePath(tenant, device)),
  remoteSessions: (
    tenant: string,
    device: string,
    csrf: string,
    signal: AbortSignal,
  ) =>
    request<unknown>(`${devicePath(tenant, device)}/remote-sessions`, {
      method: "POST",
      csrf,
      signal,
    }),
  health: (tenant: string, device: string) =>
    request<HealthView>(`${devicePath(tenant, device)}/health`),
  scripts: (tenant: string) =>
    request<ScriptSummary[]>(`/api/tenants/${tenant}/scripts`),
  script: (tenant: string, script: string) =>
    request<ScriptView>(`/api/tenants/${tenant}/scripts/${script}`),
  scriptVersion: (tenant: string, script: string, version: number) =>
    request<VersionView>(
      `/api/tenants/${tenant}/scripts/${script}/versions/${version}`,
    ),
  createScript: (
    tenant: string,
    body: { name: string; description: string; version: VersionSpec },
    csrf: string,
  ) =>
    request<ScriptView>(`/api/tenants/${tenant}/scripts`, {
      method: "POST",
      body,
      csrf,
    }),
  changeScript: (
    tenant: string,
    script: string,
    body: { name: string; description: string; archived: boolean },
    csrf: string,
  ) =>
    request<ScriptView>(`/api/tenants/${tenant}/scripts/${script}`, {
      method: "PUT",
      body,
      csrf,
    }),
  addScriptVersion: (
    tenant: string,
    script: string,
    body: { base: number; version: VersionSpec },
    csrf: string,
  ) =>
    request<ScriptView>(`/api/tenants/${tenant}/scripts/${script}/versions`, {
      method: "POST",
      body,
      csrf,
    }),
  maintenanceWindows: (tenant: string) =>
    request<WindowScope[]>(`/api/tenants/${tenant}/maintenance-windows`),
  setMaintenanceWindow: (
    tenant: string,
    level: Level,
    scope: string,
    body: WindowSpec,
    csrf: string,
  ) =>
    request<void>(
      `/api/tenants/${tenant}/maintenance-windows/${level}/${scope}`,
      { method: "PUT", body, csrf },
    ),
  clearMaintenanceWindow: (
    tenant: string,
    level: Level,
    scope: string,
    csrf: string,
  ) =>
    request<void>(
      `/api/tenants/${tenant}/maintenance-windows/${level}/${scope}`,
      { method: "DELETE", csrf },
    ),
  deviceMaintenance: (tenant: string, device: string) =>
    request<DeviceMaintenance>(`${devicePath(tenant, device)}/maintenance`),
  packages: (tenant: string) =>
    request<PackageView[]>(`/api/tenants/${tenant}/packages`),
  createPackage: (tenant: string, body: NewPackage, csrf: string) =>
    request<PackageView>(`/api/tenants/${tenant}/packages`, {
      method: "POST",
      body,
      csrf,
    }),
  addPackagePart: (
    tenant: string,
    id: string,
    part: number,
    body: Blob,
    csrf: string,
  ) =>
    request<void>(`/api/tenants/${tenant}/packages/${id}/parts/${part}`, {
      method: "PUT",
      body,
      csrf,
    }),
  completePackage: (tenant: string, id: string, csrf: string) =>
    request<PackageView>(`/api/tenants/${tenant}/packages/${id}`, {
      method: "POST",
      csrf,
    }),
  archivePackage: (tenant: string, id: string, csrf: string) =>
    request<void>(`/api/tenants/${tenant}/packages/${id}`, {
      method: "DELETE",
      csrf,
    }),
  patches: (tenant: string) =>
    request<Overview>(`/api/tenants/${tenant}/patches`),
  approvePatch: (
    tenant: string,
    approval: ApprovalKey,
    restart: boolean,
    csrf: string,
  ) =>
    request<void>(approvalPath(tenant, approval), {
      method: "PUT",
      body: { restart },
      csrf,
    }),
  withdrawPatch: (tenant: string, approval: ApprovalKey, csrf: string) =>
    request<void>(approvalPath(tenant, approval), { method: "DELETE", csrf }),
  devicePatches: (tenant: string, device: string) =>
    request<DevicePatches>(`${devicePath(tenant, device)}/patches`),
  restarts: (tenant: string, device: string) =>
    request<RestartView[]>(`${devicePath(tenant, device)}/restarts`),
  requestRestart: (
    tenant: string,
    device: string,
    body: NewRestart,
    csrf: string,
  ) =>
    request<RestartView>(`${devicePath(tenant, device)}/restarts`, {
      method: "POST",
      body,
      csrf,
    }),
  cancelRestart: (
    tenant: string,
    device: string,
    restart: string,
    csrf: string,
  ) =>
    request<void>(`${devicePath(tenant, device)}/restarts/${restart}`, {
      method: "DELETE",
      csrf,
    }),
  scriptJobs: (tenant: string) =>
    request<JobView[]>(`/api/tenants/${tenant}/script-jobs`),
  createScriptJob: (tenant: string, body: NewJob, csrf: string) =>
    request<JobView>(`/api/tenants/${tenant}/script-jobs`, {
      method: "POST",
      body,
      csrf,
    }),
  cancelScriptJob: (tenant: string, job: string, csrf: string) =>
    request<void>(`/api/tenants/${tenant}/script-jobs/${job}`, {
      method: "DELETE",
      csrf,
    }),
  terminals: (tenant: string, device: string) =>
    request<TerminalView[]>(`${devicePath(tenant, device)}/terminals`),
  stopTerminal: (
    tenant: string,
    device: string,
    terminal: string,
    csrf: string,
  ) =>
    request<void>(`${devicePath(tenant, device)}/terminals/${terminal}`, {
      method: "DELETE",
      csrf,
    }),
  audit: (tenant: string | null, body: AuditQuery, csrf: string) =>
    request<AuditPage>(
      `${tenant ? `/api/tenants/${tenant}` : "/api/platform"}/audit/search`,
      { method: "POST", body, csrf },
    ),
  backup: () => request<BackupState>("/api/platform/backup"),
  operators: () => request<Account[]>("/api/platform/operators"),
  changeOperator: (
    operator: string,
    body: { enabled: boolean; platform_admin: boolean },
    csrf: string,
  ) =>
    request<void>(`/api/platform/operators/${operator}`, {
      method: "PUT",
      body,
      csrf,
    }),
  recoverOperator: (operator: string, forget_passkeys: boolean, csrf: string) =>
    request<RecoveryCodes>(`/api/platform/operators/${operator}/recovery`, {
      method: "POST",
      body: { forget_passkeys },
      csrf,
    }),
  alertRecipients: (tenant: string) =>
    request<{ emails: string[] }>(`/api/tenants/${tenant}/alert-recipients`),
  setAlertRecipients: (tenant: string, emails: string[], csrf: string) =>
    request<void>(`/api/tenants/${tenant}/alert-recipients`, {
      method: "PUT",
      body: { emails },
      csrf,
    }),
  alertChannels: (tenant: string) =>
    request<Channel[]>(`/api/tenants/${tenant}/alert-channels`),
  addAlertChannel: (tenant: string, body: NewChannel, csrf: string) =>
    request<Channel>(`/api/tenants/${tenant}/alert-channels`, {
      method: "POST",
      body,
      csrf,
    }),
  removeAlertChannel: (tenant: string, channel: string, csrf: string) =>
    request<void>(`/api/tenants/${tenant}/alert-channels/${channel}`, {
      method: "DELETE",
      csrf,
    }),
  testAlertChannel: (tenant: string, channel: string, csrf: string) =>
    request<{ ok: boolean; error: string | null }>(
      `/api/tenants/${tenant}/alert-channels/${channel}/test`,
      { method: "POST", csrf },
    ),
  agentReleases: () => request<AgentReleases>("/api/platform/agent-releases"),
  addAgentRelease: (body: Signed, csrf: string) =>
    request<{ version: string }>("/api/platform/agent-releases", {
      method: "POST",
      body,
      csrf,
    }),
  addAgentReleasePart: (
    version: string,
    platform: string,
    part: number,
    body: Blob,
    csrf: string,
  ) =>
    request<void>(
      `/api/platform/agent-releases/${version}/${platform}/parts/${part}`,
      { method: "PUT", body, csrf },
    ),
  stageAgentRelease: (version: string, stage: ReleaseStage, csrf: string) =>
    request<void>(`/api/platform/agent-releases/${version}/stage`, {
      method: "POST",
      body: { stage },
      csrf,
    }),
  policies: (tenant: string) =>
    request<Policies>(`/api/tenants/${tenant}/policies`),
  setPolicy: (
    tenant: string,
    level: PolicyValue["level"],
    scope: string,
    key: string,
    value: number,
    csrf: string,
  ) =>
    request<void>(`/api/tenants/${tenant}/policies/${level}/${scope}/${key}`, {
      method: "PUT",
      body: { value },
      csrf,
    }),
  clearPolicy: (
    tenant: string,
    level: PolicyValue["level"],
    scope: string,
    key: string,
    csrf: string,
  ) =>
    request<void>(`/api/tenants/${tenant}/policies/${level}/${scope}/${key}`, {
      method: "DELETE",
      csrf,
    }),
  emergencyStops: (tenant: string | null) =>
    request<Stops>(
      `${tenant ? `/api/tenants/${tenant}` : "/api/platform"}/emergency-stop`,
    ),
  startStop: (tenant: string | null, reason: string, csrf: string) =>
    request<Ended>(
      `${tenant ? `/api/tenants/${tenant}` : "/api/platform"}/emergency-stop`,
      { method: "POST", body: { reason }, csrf },
    ),
  liftStop: (tenant: string | null, csrf: string) =>
    request<void>(
      `${tenant ? `/api/tenants/${tenant}` : "/api/platform"}/emergency-stop`,
      { method: "DELETE", csrf },
    ),
  verifyAudit: (tenant: string | null, csrf: string) =>
    request<AuditState>(
      `${tenant ? `/api/tenants/${tenant}` : "/api/platform"}/audit/verify`,
      { method: "POST", body: {}, csrf },
    ),
  remediations: (tenant: string) =>
    request<Remediation[]>(`/api/tenants/${tenant}/remediations`),
  createRemediation: (tenant: string, body: NewRemediation, csrf: string) =>
    request<{ id: string }>(`/api/tenants/${tenant}/remediations`, {
      method: "POST",
      body,
      csrf,
    }),
  switchRemediation: (
    tenant: string,
    rule: string,
    enabled: boolean,
    csrf: string,
  ) =>
    request<void>(`/api/tenants/${tenant}/remediations/${rule}`, {
      method: "PUT",
      body: { enabled },
      csrf,
    }),
  removeRemediation: (tenant: string, rule: string, csrf: string) =>
    request<void>(`/api/tenants/${tenant}/remediations/${rule}`, {
      method: "DELETE",
      csrf,
    }),
  runnableScripts: (tenant: string, device: string) =>
    request<Runnable[]>(`${devicePath(tenant, device)}/scripts`),
  scriptRuns: (tenant: string, device: string) =>
    request<RunSummary[]>(`${devicePath(tenant, device)}/script-runs`),
  scriptRun: (tenant: string, device: string, run: string) =>
    request<RunView>(`${devicePath(tenant, device)}/script-runs/${run}`),
  runScript: (
    tenant: string,
    device: string,
    body: {
      script: string;
      version: number;
      parameters: Record<string, string>;
    },
    csrf: string,
  ) =>
    request<RunView>(`${devicePath(tenant, device)}/script-runs`, {
      method: "POST",
      body,
      csrf,
    }),
  cancelScriptRun: (
    tenant: string,
    device: string,
    run: string,
    csrf: string,
  ) =>
    request<void>(`${devicePath(tenant, device)}/script-runs/${run}`, {
      method: "DELETE",
      csrf,
    }),
  checkUnattended: (
    tenant: string,
    device: string,
    body: {
      mode: "normal" | "administrative";
      uac: boolean;
      reason: string;
      session: SessionSelection;
    },
    csrf: string,
    signal: AbortSignal,
  ) =>
    request<unknown>(`${devicePath(tenant, device)}/unattended-check`, {
      method: "POST",
      body,
      csrf,
      signal,
    }),
  startUnattended: (
    tenant: string,
    device: string,
    body: {
      mode: "normal" | "administrative";
      uac: true;
      reason: string;
      session: SessionSelection;
    },
    csrf: string,
    signal: AbortSignal,
  ) =>
    request<unknown>(`${devicePath(tenant, device)}/unattended-requests`, {
      method: "POST",
      body,
      csrf,
      signal,
    }),
  requestRemote: (
    tenant: string,
    device: string,
    body: {
      mode: "normal" | "administrative";
      uac: boolean;
      session: SessionSelection;
      transfer: Transfer;
    },
    csrf: string,
    signal: AbortSignal,
  ) =>
    request<unknown>(`${devicePath(tenant, device)}/remote-requests`, {
      method: "POST",
      body,
      csrf,
      signal,
    }),
  remoteRequest: (
    tenant: string,
    device: string,
    id: string,
    signal: AbortSignal,
  ) =>
    request<unknown>(
      `${devicePath(tenant, device)}/remote-requests/${encodeURIComponent(id)}`,
      { signal },
    ),
  remoteChat: (tenant: string, device: string, id: string, after: number) =>
    request<unknown>(
      `${devicePath(tenant, device)}/remote-requests/${encodeURIComponent(id)}/chat/${after}`,
    ),
  sendRemoteChat: (
    tenant: string,
    device: string,
    id: string,
    text: string,
    csrf: string,
  ) =>
    request<unknown>(
      `${devicePath(tenant, device)}/remote-requests/${encodeURIComponent(id)}/chat`,
      { method: "POST", body: { text }, csrf },
    ),
  remoteIce: (tenant: string, device: string, id: string) =>
    request<unknown>(
      `${devicePath(tenant, device)}/remote-requests/${encodeURIComponent(id)}/ice`,
    ),
  remoteMedia: (
    tenant: string,
    device: string,
    id: string,
    sdp: string,
    csrf: string,
  ) =>
    request<unknown>(
      `${devicePath(tenant, device)}/remote-requests/${encodeURIComponent(id)}/media`,
      { method: "POST", body: { sdp }, csrf },
    ),
  cancelRemoteRequest: (
    tenant: string,
    device: string,
    id: string,
    csrf: string,
  ) =>
    request<void>(
      `${devicePath(tenant, device)}/remote-requests/${encodeURIComponent(id)}`,
      { method: "DELETE", csrf },
    ),
  inventory: (tenant: string, device: string) =>
    request<InventoryView>(`${devicePath(tenant, device)}/inventory`),
  policy: (tenant: string, device: string) =>
    request<EffectiveSetting[]>(`${devicePath(tenant, device)}/policy`),
  tenantUnattended: (tenant: string) =>
    request<{ enabled: boolean }>(`${tenantPath(tenant)}/unattended-policy`),
  setTenantUnattended: (tenant: string, enabled: boolean, csrf: string) =>
    request<void>(`${tenantPath(tenant)}/unattended-policy`, {
      method: "PUT",
      body: { enabled },
      csrf,
    }),
  deviceUnattended: (tenant: string, device: string) =>
    request<DeviceUnattendedPolicy>(
      `${devicePath(tenant, device)}/unattended-policy`,
    ),
  setDeviceUnattended: (
    tenant: string,
    device: string,
    body: DeviceUnattendedSpec,
    csrf: string,
  ) =>
    request<void>(`${devicePath(tenant, device)}/unattended-policy`, {
      method: "PUT",
      body,
      csrf,
    }),
  metrics: (tenant: string, device: string) =>
    request<MetricsView>(`${devicePath(tenant, device)}/metrics`),
  deviceAlerts: (tenant: string, device: string) =>
    request<AlertView[]>(`${devicePath(tenant, device)}/alerts`),
  refresh: (tenant: string, device: string, csrf: string) =>
    request<void>(`${devicePath(tenant, device)}/refresh`, {
      method: "POST",
      csrf,
    }),
  revokeDevice: (tenant: string, device: string, csrf: string) =>
    request<void>(`${devicePath(tenant, device)}/revoke`, {
      method: "POST",
      csrf,
    }),
  alerts: (tenant: string, openOnly: boolean) =>
    request<AlertView[]>(
      `${tenantPath(tenant)}/alerts${openOnly ? "/open" : ""}`,
    ),
  acknowledge: (tenant: string, alert: string, csrf: string) =>
    request<void>(
      `${tenantPath(tenant)}/alerts/${encodeURIComponent(alert)}/acknowledge`,
      { method: "POST", csrf },
    ),
  groups: (tenant: string) => request<Group[]>(`${tenantPath(tenant)}/groups`),
  pendingDevices: (tenant: string) =>
    request<PendingDevice[]>(`${tenantPath(tenant)}/devices/pending`),
  decisions: (tenant: string) =>
    request<Decision[]>(`${tenantPath(tenant)}/devices/decisions`),
  decide: (
    tenant: string,
    device: string,
    decision: "approve" | "reject",
    csrf: string,
  ) =>
    request<void>(`${devicePath(tenant, device)}/${decision}`, {
      method: "POST",
      csrf,
    }),
  makeReport: (tenant: string, report: ReportRequest, csrf: string) =>
    request<Blob>(`${tenantPath(tenant)}/reports`, {
      method: "POST",
      body: report,
      csrf,
    }),
  reportSchedules: (tenant: string) =>
    request<Schedules>(`${tenantPath(tenant)}/report-schedules`),
  addReportSchedule: (tenant: string, schedule: NewSchedule, csrf: string) =>
    request<{ id: string }>(`${tenantPath(tenant)}/report-schedules`, {
      method: "POST",
      body: schedule,
      csrf,
    }),
  removeReportSchedule: (tenant: string, schedule: string, csrf: string) =>
    request<void>(
      `${tenantPath(tenant)}/report-schedules/${encodeURIComponent(schedule)}`,
      { method: "DELETE", csrf },
    ),
  recordings: (tenant: string) =>
    request<Recording[]>(`${tenantPath(tenant)}/recordings`),
  recordingPart: (
    tenant: string,
    recording: string,
    part: number,
    csrf: string,
  ) =>
    request<Blob>(
      `${tenantPath(tenant)}/recordings/${encodeURIComponent(recording)}/parts/${part}`,
      { method: "POST", csrf },
    ),
  deleteRecording: (tenant: string, recording: string, csrf: string) =>
    request<void>(
      `${tenantPath(tenant)}/recordings/${encodeURIComponent(recording)}`,
      { method: "DELETE", csrf },
    ),
  claimQuick: (tenant: string, code: string, csrf: string) =>
    request<{ device: string; name: string }>(`${tenantPath(tenant)}/quick`, {
      method: "POST",
      body: { code },
      csrf,
    }),
  createToken: (tenant: string, spec: TokenSpec, csrf: string) =>
    request<CreatedToken>(`${tenantPath(tenant)}/enrollment-tokens`, {
      method: "POST",
      body: spec,
      csrf,
    }),
  setConnector: (
    tenant: string,
    body: {
      device_id: string;
      domain: string;
      url: string;
      ca_pem: string;
      base_dns: string[];
    },
    csrf: string,
  ) =>
    request<unknown>(`${tenantPath(tenant)}/directory-connector`, {
      method: "PUT",
      body,
      csrf,
    }),
  joinPlan: (tenant: string, device: string) =>
    request<JoinPlan | null>(`${devicePath(tenant, device)}/domain-join`),
  joinUnits: (tenant: string, device: string, csrf: string) =>
    request<{ units: string[]; truncated: boolean }>(
      `${devicePath(tenant, device)}/domain-join/units`,
      { method: "POST", csrf },
    ),
  checkJoin: (
    tenant: string,
    device: string,
    body: { unit: string; name: string },
    csrf: string,
  ) =>
    request<void>(`${devicePath(tenant, device)}/domain-join`, {
      method: "POST",
      body,
      csrf,
    }),
  startJoin: (
    tenant: string,
    device: string,
    body: { check: string; reuse: boolean },
    csrf: string,
  ) =>
    request<void>(`${devicePath(tenant, device)}/domain-join/start`, {
      method: "POST",
      body,
      csrf,
    }),
  cancelJoin: (tenant: string, device: string, join: string, csrf: string) =>
    request<void>(`${devicePath(tenant, device)}/domain-join/${join}`, {
      method: "DELETE",
      csrf,
    }),
  connector: (tenant: string) =>
    request<ConnectorView>(`${tenantPath(tenant)}/directory-connector`),
  discovered: (tenant: string) =>
    request<DiscoveredComputer[]>(`${tenantPath(tenant)}/directory/computers`),
  setGroupMember: (
    tenant: string,
    group: string,
    device: string,
    member: boolean,
    csrf: string,
  ) =>
    request<void>(
      `${tenantPath(tenant)}/groups/${encodeURIComponent(group)}/devices/${encodeURIComponent(device)}`,
      { method: member ? "PUT" : "DELETE", csrf },
    ),
};

function tenantPath(tenant: string) {
  return `/api/tenants/${encodeURIComponent(tenant)}`;
}

function devicePath(tenant: string, device: string) {
  return `${tenantPath(tenant)}/devices/${encodeURIComponent(device)}`;
}

function decode(value: string) {
  const base64 = value.replace(/-/g, "+").replace(/_/g, "/");
  const padded = base64 + "=".repeat((4 - (base64.length % 4)) % 4);
  return Uint8Array.from(atob(padded), (c) => c.charCodeAt(0));
}

function encode(buffer: ArrayBuffer | null) {
  if (!buffer) return null;
  let text = "";
  for (const byte of new Uint8Array(buffer)) text += String.fromCharCode(byte);
  return btoa(text).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

async function getCredential(options: Record<string, unknown>) {
  if (!window.PublicKeyCredential || !navigator.credentials) {
    throw new ApiError(0, "passkey_unsupported");
  }
  const allow = Array.isArray(options.allowCredentials)
    ? (options.allowCredentials as { id: string; type: string }[])
    : [];
  let credential: Credential | null;
  try {
    credential = await navigator.credentials.get({
      publicKey: {
        ...(options as unknown as PublicKeyCredentialRequestOptions),
        challenge: decode(String(options.challenge)),
        allowCredentials: allow.map((item) => ({
          type: "public-key",
          id: decode(item.id),
        })),
      },
    });
  } catch {
    throw new ApiError(0, "passkey_cancelled");
  }
  if (!(credential instanceof PublicKeyCredential)) {
    throw new ApiError(0, "passkey_cancelled");
  }
  const response = credential.response as AuthenticatorAssertionResponse;
  return {
    id: credential.id,
    rawId: encode(credential.rawId),
    type: credential.type,
    extensions: {},
    response: {
      authenticatorData: encode(response.authenticatorData),
      clientDataJSON: encode(response.clientDataJSON),
      signature: encode(response.signature),
      userHandle: encode(response.userHandle),
    },
  };
}

async function createCredential(options: Record<string, unknown>) {
  if (!window.PublicKeyCredential || !navigator.credentials) {
    throw new ApiError(0, "passkey_unsupported");
  }
  const user = options.user as {
    id: string;
    name: string;
    displayName: string;
  };
  const exclude = Array.isArray(options.excludeCredentials)
    ? (options.excludeCredentials as { id: string; type: string }[])
    : [];
  let credential: Credential | null;
  try {
    credential = await navigator.credentials.create({
      publicKey: {
        ...(options as unknown as PublicKeyCredentialCreationOptions),
        challenge: decode(String(options.challenge)),
        user: { ...user, id: decode(user.id) },
        excludeCredentials: exclude.map((item) => ({
          type: "public-key",
          id: decode(item.id),
        })),
      },
    });
  } catch {
    throw new ApiError(0, "passkey_cancelled");
  }
  if (!(credential instanceof PublicKeyCredential)) {
    throw new ApiError(0, "passkey_cancelled");
  }
  const response = credential.response as AuthenticatorAttestationResponse;
  return {
    id: credential.id,
    rawId: encode(credential.rawId),
    type: credential.type,
    extensions: {},
    response: {
      attestationObject: encode(response.attestationObject),
      clientDataJSON: encode(response.clientDataJSON),
    },
  };
}

/**
 * Opens the session status channel; `onEnd` runs when the server closes it.
 * While a tenant is watched, `onChange` runs when its devices change; the notice carries no details.
 */
export function watchSession(
  csrf: string,
  onEnd: () => void,
  tenant: string | null = null,
  onChange: () => void = () => {},
) {
  const scheme = location.protocol === "https:" ? "wss:" : "ws:";
  const socket = new WebSocket(
    `${scheme}//${location.host}/api/session/socket`,
  );
  let closed = false;
  socket.onopen = () => {
    socket.send(JSON.stringify({ csrf_token: csrf }));
    if (tenant) socket.send(JSON.stringify({ type: "watch", tenant }));
  };
  socket.onmessage = (event) => {
    try {
      const message: unknown = JSON.parse(String(event.data));
      if (
        typeof message === "object" &&
        message !== null &&
        "type" in message &&
        message.type === "devices_changed" &&
        "tenant" in message &&
        message.tenant === tenant
      )
        onChange();
    } catch {}
  };
  socket.onclose = () => {
    if (!closed) onEnd();
  };
  return () => {
    closed = true;
    socket.close();
  };
}
