export const LANGUAGES = [
  "powershell51",
  "powershell7",
  "cmd",
  "bash",
] as const;
export type ScriptLanguage = (typeof LANGUAGES)[number];

export type Parameter = {
  name: string;
  label: string;
  required: boolean;
  secret: boolean;
  default?: string;
};
export type ScriptSummary = {
  id: string;
  name: string;
  description: string;
  archived: boolean;
  version: number;
  language: ScriptLanguage;
  updated_at: number;
};
export type ScriptView = ScriptSummary & {
  versions: {
    version: number;
    sha256: string;
    note: string;
    created_by: string | null;
    created_at: number;
  }[];
};
export type VersionSpec = {
  language: ScriptLanguage;
  body: string;
  parameters: Parameter[];
  timeout_seconds: number;
  note: string;
};
export type VersionView = VersionSpec & { version: number; sha256: string };
export type Runnable = {
  id: string;
  name: string;
  description: string;
  version: number;
  language: ScriptLanguage;
  parameters: Parameter[];
  timeout_seconds: number;
};
export type RunStatus =
  | "pending"
  | "running"
  | "exited"
  | "timed_out"
  | "cancelled"
  | "refused"
  | "lost";
export type RunSummary = {
  id: string;
  script_id: string;
  name: string;
  version: number;
  operator: string | null;
  identity: string;
  status: RunStatus;
  reason: string | null;
  exit_code: number | null;
  created_at: number;
  started_at: number | null;
  finished_at: number | null;
};
export type RunView = RunSummary & {
  parameters: { name: string; value?: string; secret: boolean }[];
  output: string;
  errors: string;
  truncated: boolean;
};

export const MAX_BODY = 65_536;
export const MAX_PARAMETERS = 32;

/** What the editor holds; numbers stay text until the form is sent. */
export type Draft = {
  name: string;
  description: string;
  language: ScriptLanguage;
  body: string;
  parameters: Parameter[];
  timeout: string;
  note: string;
};

export function emptyDraft(): Draft {
  return {
    name: "",
    description: "",
    language: "powershell51",
    body: "",
    parameters: [],
    timeout: "300",
    note: "",
  };
}

export type DraftProblem = "name" | "body" | "parameters" | "timeout";

const line = (text: string, most: number) =>
  // biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are what this refuses
  text.trim().length <= most && !/[\u0000-\u001f\u007f]/.test(text);

/** The first thing the server would refuse, so the editor can point at it. */
export function draftProblem(draft: Draft): DraftProblem | null {
  if (!draft.name.trim() || !line(draft.name, 120)) return "name";
  const bytes = new TextEncoder().encode(draft.body).length;
  if (!draft.body.trim() || bytes > MAX_BODY || draft.body.includes("\0"))
    return "body";
  const names = draft.parameters.map((item) => item.name.toLowerCase());
  if (
    draft.parameters.length > MAX_PARAMETERS ||
    new Set(names).size !== names.length ||
    draft.parameters.some(
      (item) =>
        !/^[A-Za-z][A-Za-z0-9_]{0,63}$/.test(item.name) ||
        !line(item.label, 120),
    )
  )
    return "parameters";
  if (!/^\d{1,4}$/.test(draft.timeout)) return "timeout";
  const seconds = Number(draft.timeout);
  return seconds >= 1 && seconds <= 3600 ? null : "timeout";
}

export function versionSpec(draft: Draft): VersionSpec {
  return {
    language: draft.language,
    body: draft.body,
    parameters: draft.parameters.map((item) => ({
      name: item.name,
      label: item.label.trim(),
      required: item.required,
      secret: item.secret,
      // A secret never gets a stored default.
      ...(item.secret || !item.default ? {} : { default: item.default }),
    })),
    timeout_seconds: Number(draft.timeout),
    note: draft.note.trim(),
  };
}

export function draftFor(script: ScriptView, version: VersionView): Draft {
  return {
    name: script.name,
    description: script.description,
    language: version.language,
    body: version.body,
    parameters: version.parameters,
    timeout: String(version.timeout_seconds),
    note: "",
  };
}

/** The values of a run; empty ones are left out, so their default applies on the server. */
export function runValues(
  parameters: Parameter[],
  entered: Record<string, string>,
): { values: Record<string, string>; missing: string[] } {
  const values: Record<string, string> = {};
  const missing: string[] = [];
  for (const parameter of parameters) {
    const value = entered[parameter.name] ?? "";
    if (value !== "") values[parameter.name] = value;
    else if (parameter.required && !parameter.default)
      missing.push(parameter.name);
  }
  return { values, missing };
}

export function open(status: RunStatus) {
  return status === "pending" || status === "running";
}

/** Whether a finished run did what it should. */
export function succeeded(run: Pick<RunSummary, "status" | "exit_code">) {
  return run.status === "exited" && run.exit_code === 0;
}

/** The interpreters a platform has; the agent still refuses what is not installed. */
export function runsOn(
  language: ScriptLanguage,
  platform: "windows" | "linux",
) {
  return platform === "windows"
    ? language !== "bash"
    : language === "bash" || language === "powershell7";
}
