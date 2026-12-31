import {
  type ReactNode,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { AccessView, CustomersView } from "./Access";
import {
  ApiError,
  api,
  type Session,
  type SignedIn,
  type Tenant,
  type TenantContext,
  watchSession,
} from "./api";
import { AuditView } from "./audit/AuditView";
import { BackupPanel } from "./backup/BackupPanel";
import { AlertsView } from "./devices/AlertsView";
import { CommandPalette } from "./devices/CommandPalette";
import { type Tab, useDeviceActions } from "./devices/DeviceMenu";
import { DevicePage } from "./devices/DevicePage";
import { DevicesView } from "./devices/DevicesView";
import { DiscoveryView } from "./devices/DiscoveryView";
import { Groups } from "./directories/Groups";
import { Providers } from "./directories/Providers";
import { StopBanner, StopPanel } from "./halt/EmergencyStop";
import { Icon, type IconName } from "./Icon";
import { type Copy, type Language, translations } from "./i18n";
import { MaintenanceWindows } from "./maintenance/MaintenanceWindows";
import { Notifications } from "./notifications/Notifications";
import { Operators } from "./operators/Operators";
import { Packages } from "./packages/Packages";
import { Patches } from "./patches/Patches";
import { permissionNames } from "./permissions";
import { type Preferences, remember, stored } from "./preferences";
import { alertsOf } from "./push/model";
import { Push } from "./push/Push";
import { QuickSupport } from "./quick/QuickSupport";
import { Recordings } from "./recordings/Recordings";
import { AgentReleases } from "./releases/AgentReleases";
import { UpdateRings } from "./releases/UpdateRings";
import { Reports } from "./reports/Reports";
import { Retention } from "./retention/Retention";
import { errorText, PreferenceControls } from "./SignIn";
import { Remediations } from "./scripts/Remediations";
import { ScriptJobs } from "./scripts/ScriptJobs";
import { ScriptLibrary } from "./scripts/ScriptLibrary";
import { freshPasskey } from "./unattended/model";
import { UnattendedPolicy } from "./unattended/UnattendedPolicy";

export type SignOutReason = "ended" | "signed-out";

type Section =
  | "overview"
  | "devices"
  | "discovery"
  | "alerts"
  | "automation"
  | "access"
  | "audit"
  | "customers"
  | "platformAudit"
  | "sessions";

/** Any of these opens the automation page; each part checks its own. */
const automationRights = [
  "script.execute",
  "script.manage",
  "updates.manage",
  "policy.manage",
  "package.manage",
];

const requirements: Record<Section, string[]> = {
  overview: [],
  devices: ["device.read"],
  discovery: ["device.enroll", "directory.discover"],
  alerts: ["monitor.read"],
  automation: automationRights,
  access: ["access.manage"],
  audit: ["audit.read", "report.read", "recording.read"],
  customers: [],
  platformAudit: [],
  sessions: [],
};
const tenantSections: [Section, IconName][] = [
  ["overview", "overview"],
  ["devices", "monitor"],
  ["discovery", "search"],
  ["alerts", "alert"],
  ["automation", "bolt"],
  ["access", "shield"],
  ["audit", "list"],
];

type Load<T> =
  | { state: "loading" }
  | { state: "ready"; value: T }
  | { state: "missing" }
  | { state: "error"; error: unknown };

function initials(name: string) {
  return (
    name
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 2)
      .map((part) => part[0]?.toLocaleUpperCase())
      .join("") || "?"
  );
}

function Empty({
  icon,
  title,
  hint,
  action,
}: {
  icon: IconName;
  title: string;
  hint: string;
  action?: ReactNode;
}) {
  return (
    <div className="empty-state" role="status">
      <span className="empty-icon">
        <Icon name={icon} size={25} />
      </span>
      <h2>{title}</h2>
      <p>{hint}</p>
      {action}
    </div>
  );
}

export function Shell({
  preferences,
  signedIn,
  onSignedOut,
  onSessionReplaced,
}: {
  preferences: Preferences;
  signedIn: SignedIn;
  onSignedOut: (reason: SignOutReason) => void;
  onSessionReplaced: (session: SignedIn) => void;
}) {
  const { language } = preferences;
  const t = translations[language];
  const operator = signedIn.session.operator_id;
  const tenantKey = `midas.tenant.${operator}`;
  const [tenants, setTenants] = useState<Load<Tenant[]>>({ state: "loading" });
  const [tenantId, setTenantId] = useState<string | null>(null);
  const [context, setContext] = useState<Load<TenantContext>>({
    state: "loading",
  });
  const [section, setSection] = useState<Section>("overview");
  const [device, setDevice] = useState<{ id: string; tab: Tab } | null>(null);
  const [deviceName, setDeviceName] = useState<string | null>(null);
  const [changes, setChanges] = useState(0);
  const [searching, setSearching] = useState(false);
  const [reload, setReload] = useState(0);
  const heading = useRef<HTMLHeadingElement>(null);
  const firstRender = useRef(true);
  const confirmingIdentity = useRef(false);

  const fail = useCallback(
    (error: unknown) => {
      if (error instanceof ApiError && error.status === 401) {
        onSignedOut("ended");
        return true;
      }
      return false;
    },
    [onSignedOut],
  );

  /** A passkey sign-in that stays fresh for at least `margin` more seconds. */
  const confirmIdentity = async (force = false, margin = 0) => {
    if (!force && freshPasskey(signedIn.session, Date.now() / 1000 + margin))
      return signedIn.csrf_token;
    confirmingIdentity.current = true;
    let confirmed: SignedIn;
    try {
      confirmed = await api.passkey(signedIn.operator.login);
    } finally {
      confirmingIdentity.current = false;
    }
    if (confirmed.session.operator_id !== operator) {
      onSignedOut("ended");
      throw new ApiError(401, "authentication_failed");
    }
    onSessionReplaced(confirmed);
    return confirmed.csrf_token;
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: the reload counter re-requests the data
  useEffect(() => {
    let active = true;
    setTenants({ state: "loading" });
    api.tenants().then(
      (items) => {
        if (!active) return;
        setTenants({ state: "ready", value: items });
        const saved = stored(
          tenantKey,
          items.map((item) => item.id),
          "",
        );
        // A tapped notification leads to the alerts of its customer.
        const told = alertsOf(window.location.hash);
        if (told) {
          window.history.replaceState(null, "", window.location.pathname);
          if (items.some((item) => item.id === told)) {
            setTenantId(told);
            setSection("alerts");
            return;
          }
        }
        setTenantId(saved || items[0]?.id || null);
      },
      (error) => {
        if (active && !fail(error)) setTenants({ state: "error", error });
      },
    );
    return () => {
      active = false;
    };
  }, [tenantKey, reload, fail]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the reload counter re-requests the data
  useEffect(() => {
    if (!tenantId) return;
    let active = true;
    remember(tenantKey, tenantId);
    setDevice(null);
    setContext({ state: "loading" });
    api.tenant(tenantId).then(
      (value) => active && setContext({ state: "ready", value }),
      (error) => {
        if (!active || fail(error)) return;
        setContext(
          error instanceof ApiError && error.status === 404
            ? { state: "missing" }
            : { state: "error", error },
        );
      },
    );
    return () => {
      active = false;
    };
  }, [tenantId, tenantKey, reload, fail]);

  useEffect(() => {
    let stop = () => {};
    let active = true;
    let retry: ReturnType<typeof setTimeout> | undefined;
    const connect = () => {
      stop = watchSession(
        signedIn.csrf_token,
        () => {
          if (confirmingIdentity.current) {
            retry = setTimeout(connect, 5000);
            return;
          }
          api.session().then(
            () => {
              if (!active) return;
              retry = setTimeout(connect, 5000);
              setChanges((n) => n + 1);
            },
            (error) => {
              if (active && !fail(error)) retry = setTimeout(connect, 5000);
            },
          );
        },
        tenantId,
        () => setChanges((n) => n + 1),
      );
    };
    connect();
    return () => {
      active = false;
      clearTimeout(retry);
      stop();
    };
  }, [signedIn.csrf_token, fail, tenantId]);

  const capabilities =
    context.state === "ready" ? context.value.capabilities : [];
  const allowed = (target: Section) =>
    requirements[target].length === 0 ||
    requirements[target].some((permission) =>
      capabilities.includes(permission),
    );
  const tenantName =
    tenants.state === "ready"
      ? tenants.value.find((item) => item.id === tenantId)?.name
      : undefined;
  const title = t[section];
  useEffect(() => {
    if (!("serviceWorker" in navigator)) return;
    const told = (event: MessageEvent) => {
      const tenant = alertsOf(`#alerts=${event.data?.tenant ?? ""}`);
      if (event.data?.type !== "alerts" || !tenant) return;
      if (tenants.state !== "ready") return;
      if (!tenants.value.some((item) => item.id === tenant)) return;
      setTenantId(tenant);
      setSection("alerts");
    };
    navigator.serviceWorker.addEventListener("message", told);
    return () => navigator.serviceWorker.removeEventListener("message", told);
  }, [tenants]);

  const openDevice = useCallback((id: string, tab: Tab) => {
    setSection("devices");
    setDeviceName(null);
    setDevice({ id, tab });
  }, []);
  const deviceTitle = device ? (deviceName ?? t.loading) : null;
  const paletteActions = useDeviceActions({
    tenant: tenantId ?? "",
    tenantName: tenantName ?? "",
    csrf: signedIn.csrf_token,
    t,
    fail,
    onOpen: openDevice,
    onChanged: () => setChanges((n) => n + 1),
  });
  const canSearch = tenantId !== null && context.state === "ready";
  useEffect(() => {
    if (!canSearch) return;
    const shortcut = (event: KeyboardEvent) => {
      if (
        (event.ctrlKey || event.metaKey) &&
        event.key.toLowerCase() === "k" &&
        !document.querySelector("dialog[open]")
      ) {
        event.preventDefault();
        setSearching(true);
      }
    };
    document.addEventListener("keydown", shortcut);
    return () => document.removeEventListener("keydown", shortcut);
  }, [canSearch]);

  useEffect(() => {
    document.title = ["MIDAS", tenantName, deviceTitle ?? title]
      .filter(Boolean)
      .join(" · ");
  }, [tenantName, title, deviceTitle]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: focus moves to the heading after navigation
  useEffect(() => {
    if (firstRender.current) {
      firstRender.current = false;
      return;
    }
    heading.current?.focus();
  }, [section, device?.id]);

  const signOut = async () => {
    try {
      await api.logout(signedIn.csrf_token);
    } catch {}
    onSignedOut("signed-out");
  };

  const navItem = (target: Section, icon: IconName) => {
    if (!allowed(target) && target !== section) return null;
    return (
      <button
        key={target}
        type="button"
        className={section === target ? "nav-item active" : "nav-item"}
        onClick={() => {
          setSection(target);
          setDevice(null);
        }}
        aria-current={section === target && !device ? "page" : undefined}
      >
        <Icon name={icon} />
        <span>{t[target]}</span>
      </button>
    );
  };

  const description: Record<Section, string> = {
    overview: t.signedOverviewDescription,
    devices: t.devicesDescription,
    discovery: t.discoveryDescription,
    alerts: t.alertsDescription,
    automation: t.automationDescription,
    access: t.accessDescription,
    audit: t.auditDescription,
    customers: t.customersAdminDescription,
    platformAudit: t.platformAuditDescription,
    sessions: t.sessionsDescription,
  };

  let content: ReactNode;
  if (section === "customers" && signedIn.operator.platform_admin) {
    content = (
      <div className="access-sections">
        <StopPanel
          tenant={null}
          tenantName=""
          t={t}
          language={language}
          csrf={signedIn.csrf_token}
          changes={changes}
          fail={fail}
          confirmIdentity={confirmIdentity}
          onChanged={() => setChanges((n) => n + 1)}
        />
        <BackupPanel t={t} language={language} changes={changes} fail={fail} />
        <AgentReleases
          t={t}
          language={language}
          changes={changes}
          fail={fail}
          confirmIdentity={confirmIdentity}
        />
        <Operators
          self={signedIn.session.operator_id}
          t={t}
          language={language}
          changes={changes}
          fail={fail}
          confirmIdentity={confirmIdentity}
        />
        <Providers
          tenants={tenants.state === "ready" ? tenants.value : []}
          t={t}
          language={language}
          changes={changes}
          fail={fail}
          confirmIdentity={confirmIdentity}
        />
        <CustomersView
          t={t}
          csrf={signedIn.csrf_token}
          fail={fail}
          onTenantCreated={() => setReload((n) => n + 1)}
        />
      </div>
    );
  } else if (section === "platformAudit" && signedIn.operator.platform_admin) {
    content = (
      <AuditView
        key="platform"
        tenant={null}
        t={t}
        language={language}
        csrf={signedIn.csrf_token}
        fail={fail}
      />
    );
  } else if (section === "sessions") {
    content = (
      <div className="access-sections">
        <Sessions
          t={t}
          language={language}
          current={signedIn}
          fail={fail}
          onSignedOut={onSignedOut}
          onSessionReplaced={onSessionReplaced}
        />
        <Push
          csrf={signedIn.csrf_token}
          t={t}
          language={language}
          fail={fail}
        />
      </div>
    );
  } else if (tenants.state === "loading") {
    content = <p className="loading-line">{t.loading}</p>;
  } else if (tenants.state === "error") {
    content = (
      <Empty
        icon="info"
        title={t.unavailableTitle}
        hint={errorText(tenants.error, t)}
        action={
          <button
            type="button"
            className="button secondary"
            onClick={() => setReload((n) => n + 1)}
          >
            {t.retry}
          </button>
        }
      />
    );
  } else if (tenants.state !== "ready" || tenants.value.length === 0) {
    content = (
      <Empty icon="building" title={t.noTenantsTitle} hint={t.noTenantsHint} />
    );
  } else if (context.state === "loading") {
    content = <p className="loading-line">{t.loading}</p>;
  } else if (context.state === "missing" || context.state === "error") {
    content = (
      <Empty
        icon="info"
        title={t.tenantErrorTitle}
        hint={
          context.state === "missing"
            ? t.tenantMissing
            : errorText(context.error, t)
        }
        action={
          <button
            type="button"
            className="button secondary"
            onClick={() => setReload((n) => n + 1)}
          >
            {t.retry}
          </button>
        }
      />
    );
  } else if (!allowed(section)) {
    content = (
      <Empty
        icon="shield"
        title={t.noPermissionTitle}
        hint={t.noPermissionHint}
        action={
          <button
            type="button"
            className="button secondary"
            onClick={() => setSection("overview")}
          >
            {t.overview}
          </button>
        }
      />
    );
  } else if (section === "overview") {
    content = (
      <div className="access-sections" key={tenantId}>
        {tenantId &&
          context.state === "ready" &&
          context.value.tenant_wide.includes("emergency.stop") && (
            <StopPanel
              tenant={tenantId}
              tenantName={tenantName ?? ""}
              t={t}
              language={language}
              csrf={signedIn.csrf_token}
              changes={changes}
              fail={fail}
              confirmIdentity={confirmIdentity}
              onChanged={() => setChanges((n) => n + 1)}
            />
          )}
        <section className="panel permissions-panel">
          <div className="panel-heading">
            <div className="panel-title">
              <Icon name="shield" />
              <h2>{t.permissionsTitle}</h2>
              <span className="count-badge">{capabilities.length}</span>
            </div>
          </div>
          <p className="panel-description">{t.permissionsHint}</p>
          {capabilities.length === 0 ? (
            <p className="muted permissions-empty">{t.noPermissions}</p>
          ) : (
            <ul className="permission-list">
              {capabilities.map((permission) => (
                <li key={permission}>
                  <Icon name="check" size={15} />
                  {permissionNames[language][permission] ?? permission}
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
    );
  } else if (section === "access" && tenantId) {
    content = (
      <div className="access-sections" key={tenantId}>
        {context.state === "ready" &&
          context.value.tenant_wide.includes("access.manage") && (
            <UnattendedPolicy
              tenant={tenantId}
              tenantName={tenantName ?? ""}
              manage
              language={language}
              changes={changes}
              confirmIdentity={confirmIdentity}
              fail={fail}
            />
          )}
        {context.state === "ready" &&
          context.value.tenant_wide.includes("access.manage") && (
            <Groups
              tenant={tenantId}
              t={t}
              language={language}
              changes={changes}
              fail={fail}
              confirmIdentity={confirmIdentity}
            />
          )}
        <AccessView
          tenant={tenantId}
          t={t}
          language={language}
          csrf={signedIn.csrf_token}
          fail={fail}
        />
      </div>
    );
  } else if (section === "devices" && tenantId && context.state === "ready") {
    content = device ? (
      <DevicePage
        key={`${tenantId}-${device.id}`}
        tenant={tenantId}
        tenantName={tenantName ?? ""}
        access={context.value}
        t={t}
        language={language}
        csrf={signedIn.csrf_token}
        fail={fail}
        changes={changes}
        confirmIdentity={confirmIdentity}
        deviceId={device.id}
        tab={device.tab}
        onTab={(tab) => setDevice({ id: device.id, tab })}
        onOpen={openDevice}
        onIdentity={setDeviceName}
      />
    ) : (
      <div className="scripts-page">
        <DevicesView
          key={tenantId}
          tenant={tenantId}
          tenantName={tenantName ?? ""}
          access={context.value}
          t={t}
          language={language}
          csrf={signedIn.csrf_token}
          fail={fail}
          changes={changes}
          onOpen={openDevice}
        />
        {["remote.view", "remote.control"].every((permission) =>
          context.value.tenant_wide.includes(permission),
        ) && (
          <QuickSupport
            key={`quick-${tenantId}`}
            tenant={tenantId}
            csrf={signedIn.csrf_token}
            t={t}
            language={language}
            fail={fail}
            onOpen={(device) => openDevice(device, "support")}
          />
        )}
      </div>
    );
  } else if (section === "discovery" && tenantId && context.state === "ready") {
    content = (
      <DiscoveryView
        key={tenantId}
        tenant={tenantId}
        tenantName={tenantName ?? ""}
        access={context.value}
        t={t}
        language={language}
        csrf={signedIn.csrf_token}
        fail={fail}
        changes={changes}
        onOpen={openDevice}
        confirmIdentity={confirmIdentity}
      />
    );
  } else if (section === "audit" && tenantId && context.state === "ready") {
    content = (
      <div className="scripts-page">
        {context.value.capabilities.includes("audit.read") && (
          <AuditView
            key={tenantId}
            tenant={tenantId}
            t={t}
            language={language}
            csrf={signedIn.csrf_token}
            fail={fail}
          />
        )}
        {context.value.tenant_wide.includes("report.read") && (
          <Reports
            key={`reports-${tenantId}`}
            tenant={tenantId}
            manage={context.value.tenant_wide.includes("report.manage")}
            csrf={signedIn.csrf_token}
            t={t}
            language={language}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
        {context.value.tenant_wide.includes("recording.read") && (
          <Recordings
            key={`recordings-${tenantId}`}
            tenant={tenantId}
            manage={context.value.tenant_wide.includes("recording.manage")}
            t={t}
            language={language}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
      </div>
    );
  } else if (section === "alerts" && tenantId && context.state === "ready") {
    content = (
      <div className="scripts-page">
        <AlertsView
          key={tenantId}
          tenant={tenantId}
          access={context.value}
          t={t}
          language={language}
          csrf={signedIn.csrf_token}
          fail={fail}
          changes={changes}
          onOpen={openDevice}
        />
        {context.value.tenant_wide.includes("policy.manage") && (
          <Notifications
            key={`notifications-${tenantId}`}
            tenant={tenantId}
            t={t}
            language={language}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
      </div>
    );
  } else if (
    section === "automation" &&
    tenantId &&
    context.state === "ready" &&
    automationRights.some((permission) =>
      context.value.tenant_wide.includes(permission),
    )
  ) {
    content = (
      <div className="scripts-page">
        {["script.manage", "script.execute"].some((permission) =>
          context.value.tenant_wide.includes(permission),
        ) && (
          <ScriptLibrary
            key={tenantId}
            tenant={tenantId}
            manage={context.value.tenant_wide.includes("script.manage")}
            t={t}
            language={language}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
        {context.value.tenant_wide.includes("script.execute") && (
          <ScriptJobs
            key={`jobs-${tenantId}`}
            tenant={tenantId}
            t={t}
            language={language}
            csrf={signedIn.csrf_token}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
        {context.value.tenant_wide.includes("script.execute") && (
          <Remediations
            key={`remediations-${tenantId}`}
            tenant={tenantId}
            t={t}
            language={language}
            csrf={signedIn.csrf_token}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
        {context.value.tenant_wide.includes("updates.manage") && (
          <Patches
            key={`patches-${tenantId}`}
            tenant={tenantId}
            t={t}
            language={language}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
        {["package.manage", "updates.manage"].some((permission) =>
          context.value.tenant_wide.includes(permission),
        ) && (
          <Packages
            key={`packages-${tenantId}`}
            tenant={tenantId}
            manage={context.value.tenant_wide.includes("package.manage")}
            approve={context.value.tenant_wide.includes("updates.manage")}
            t={t}
            language={language}
            csrf={signedIn.csrf_token}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
        {context.value.tenant_wide.includes("policy.manage") && (
          <MaintenanceWindows
            key={`maintenance-${tenantId}`}
            tenant={tenantId}
            t={t}
            language={language}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
        {context.value.tenant_wide.includes("policy.manage") && (
          <Retention
            key={`retention-${tenantId}`}
            tenant={tenantId}
            t={t}
            language={language}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
        {context.value.tenant_wide.includes("policy.manage") && (
          <UpdateRings
            key={`rings-${tenantId}`}
            tenant={tenantId}
            t={t}
            language={language}
            changes={changes}
            fail={fail}
            confirmIdentity={confirmIdentity}
          />
        )}
      </div>
    );
  } else {
    content = (
      <Empty
        icon="clock"
        title={t.sectionPendingTitle}
        hint={t.sectionPendingHint}
      />
    );
  }

  return (
    <div className="app-shell">
      <a className="skip-link" href="#main">
        {t.skip}
      </a>
      <aside className="sidebar">
        <div className="brand">
          <span className="brand-symbol" aria-hidden="true">
            <i />
            <i />
            <i />
          </span>
          <div>
            <strong>MIDAS</strong>
            <span>{t.console}</span>
          </div>
        </div>
        <nav aria-label={t.console}>
          <div className="nav-group">
            <p className="nav-label">{tenantName ?? t.tenant}</p>
            {tenantSections.map(([target, icon]) => navItem(target, icon))}
          </div>
          {signedIn.operator.platform_admin && (
            <div className="nav-group">
              <p className="nav-label">{t.platform}</p>
              {navItem("customers", "building")}
              {navItem("platformAudit", "list")}
            </div>
          )}
          <div className="nav-group">
            <p className="nav-label">{t.account}</p>
            {navItem("sessions", "clock")}
          </div>
        </nav>
        <div className="sidebar-bottom">
          <div className="operator">
            <span className="avatar" aria-hidden="true">
              {initials(signedIn.operator.display_name)}
            </span>
            <div>
              <strong>{signedIn.operator.display_name}</strong>
              <small>{signedIn.operator.login}</small>
            </div>
          </div>
        </div>
      </aside>
      <div className="workspace">
        <header className="topbar">
          <div className="breadcrumbs">
            <span>{tenantName ?? t.account}</span>
            <Icon name="chevron" size={13} />
            {deviceTitle ? (
              <>
                <span>{title}</span>
                <Icon name="chevron" size={13} />
                <strong>{deviceTitle}</strong>
              </>
            ) : (
              <strong>{title}</strong>
            )}
          </div>
          {tenants.state === "ready" && tenants.value.length > 0 && (
            <label className="customer-select tenant-select">
              <Icon name="building" />
              <span className="sr-only">{t.chooseTenant}</span>
              <select
                value={tenantId ?? ""}
                onChange={(event) => setTenantId(event.target.value)}
              >
                {tenants.value.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.name}
                  </option>
                ))}
              </select>
            </label>
          )}
          {canSearch && (
            <button
              type="button"
              className="palette-open"
              onClick={() => setSearching(true)}
            >
              <Icon name="search" size={15} />
              <span>{t.paletteButton}</span>
              <kbd>Ctrl K</kbd>
            </button>
          )}
          <div className="topbar-tools">
            <PreferenceControls {...preferences} />
            <span className="topbar-divider" />
            <span className="sr-only">
              {t.signedInAs}: {signedIn.operator.display_name}
            </span>
            <button
              type="button"
              className="button secondary signout-button"
              onClick={signOut}
            >
              <Icon name="arrow" size={15} />
              {t.signOut}
            </button>
          </div>
        </header>
        <main id="main" tabIndex={-1}>
          <div className="page-heading">
            <div>
              {device && (
                <button
                  type="button"
                  className="back-link"
                  onClick={() => setDevice(null)}
                >
                  <Icon name="back" size={15} />
                  {t.backToDevices}
                </button>
              )}
              {section !== "sessions" &&
                section !== "customers" &&
                section !== "platformAudit" &&
                tenantName &&
                !device && (
                  <p className="eyebrow">
                    {t.tenant}: {tenantName}
                  </p>
                )}
              <h1 ref={heading} tabIndex={-1}>
                {deviceTitle ?? title}
              </h1>
              <p className="page-description">
                {device ? t.devicePageDescription : description[section]}
              </p>
            </div>
          </div>
          {tenantId && context.state === "ready" && (
            <StopBanner
              key={tenantId}
              tenant={tenantId}
              tenantName={tenantName ?? ""}
              t={t}
              language={language}
              changes={changes}
              fail={fail}
            />
          )}
          {content}
        </main>
      </div>
      {searching && canSearch && context.state === "ready" && tenantId && (
        <CommandPalette
          tenant={tenantId}
          tenantName={tenantName ?? ""}
          access={context.value}
          t={t}
          language={language}
          fail={fail}
          sections={tenantSections
            .filter(([target]) => allowed(target))
            .map(([target]) => ({ id: target, label: t[target] }))}
          onSection={(target) => {
            setSection(target as Section);
            setDevice(null);
          }}
          onOpen={openDevice}
          onAction={(target, action) => void paletteActions.run(target, action)}
          onClose={() => setSearching(false)}
        />
      )}
      <div className="palette-feedback">{paletteActions.element}</div>
    </div>
  );
}

function Sessions({
  t,
  language,
  current,
  fail,
  onSignedOut,
  onSessionReplaced,
}: {
  t: Copy;
  language: Language;
  current: SignedIn;
  fail: (error: unknown) => boolean;
  onSignedOut: (reason: SignOutReason) => void;
  onSessionReplaced: (session: SignedIn) => void;
}) {
  const [items, setItems] = useState<Load<Session[]>>({ state: "loading" });
  const [error, setError] = useState<string | null>(null);
  const [reload, setReload] = useState(0);
  const format = new Intl.DateTimeFormat(language, {
    dateStyle: "medium",
    timeStyle: "short",
  });
  const time = (seconds: number) => format.format(new Date(seconds * 1000));
  const methods = {
    passkey: t.sessionMethodPasskey,
    password_totp: t.sessionMethodPassword,
    recovery_code: t.sessionMethodRecovery,
    directory: t.methodDirectory,
    oidc: t.methodOidc,
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: the reload counter re-requests the data
  useEffect(() => {
    let active = true;
    setItems({ state: "loading" });
    api.sessions().then(
      (value) => active && setItems({ state: "ready", value }),
      (failure) => {
        if (active && !fail(failure))
          setItems({ state: "error", error: failure });
      },
    );
    return () => {
      active = false;
    };
  }, [reload, fail, current.session.id]);

  const revoke = async (id: string) => {
    setError(null);
    try {
      await api.revoke(id, current.csrf_token);
      if (id === current.session.id) onSignedOut("signed-out");
      else setReload((n) => n + 1);
    } catch (failure) {
      if (!fail(failure)) setError(t.revokeFailed);
    }
  };

  if (items.state === "loading")
    return <p className="loading-line">{t.loading}</p>;
  if (items.state !== "ready")
    return (
      <Empty
        icon="info"
        title={t.unavailableTitle}
        hint={
          items.state === "error"
            ? errorText(items.error, t)
            : t.unavailableHint
        }
        action={
          <button
            type="button"
            className="button secondary"
            onClick={() => setReload((n) => n + 1)}
          >
            {t.retry}
          </button>
        }
      />
    );
  const addPasskey = async () => {
    setError(null);
    try {
      onSessionReplaced(await api.addPasskey(current.csrf_token));
    } catch (failure) {
      if (!fail(failure)) setError(errorText(failure, t));
    }
  };
  return (
    <section className="panel sessions-panel">
      <div className="passkey-row">
        <p className="muted">{t.addPasskeyHint}</p>
        <button type="button" className="button primary" onClick={addPasskey}>
          {t.addPasskey}
        </button>
      </div>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <ul className="session-list">
        {items.value.map((item) => (
          <li key={item.id}>
            <div>
              <strong>
                {methods[item.authentication_method]}
                {item.id === current.session.id && (
                  <span className="count-badge current-badge">
                    {t.currentSession}
                  </span>
                )}
              </strong>
              <dl>
                <div>
                  <dt>{t.signedInAt}</dt>
                  <dd>{time(item.created_at)}</dd>
                </div>
                <div>
                  <dt>{t.lastActivity}</dt>
                  <dd>{time(item.last_seen_at)}</dd>
                </div>
                <div>
                  <dt>{t.expires}</dt>
                  <dd>{time(item.expires_at)}</dd>
                </div>
              </dl>
            </div>
            <button
              type="button"
              className="button secondary"
              onClick={() => revoke(item.id)}
            >
              {item.id === current.session.id ? t.signOut : t.revoke}
            </button>
          </li>
        ))}
      </ul>
      {items.value.length <= 1 && (
        <p className="muted permissions-empty">{t.noSessions}</p>
      )}
    </section>
  );
}
