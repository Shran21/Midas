export type Stage =
  | "uploading"
  | "ready"
  | "test"
  | "pilot"
  | "all"
  | "stopped";

export type Release = {
  version: string;
  rollback_to: string;
  published_at: string;
  stage: Stage;
  stopped_reason: string | null;
  changed_at: number;
  files: { platform: string; name: string; size: number; ready: boolean }[];
  results: { status: Status; devices: number }[];
  /** Who could not get it in the last round, and why. */
  waiting: { status: string; devices: number }[];
};

export type Status =
  | "offered"
  | "installing"
  | "done"
  | "refused"
  | "returned"
  | "failed";

export type Installed = {
  version: string;
  package: string | null;
  devices: number;
  known: boolean;
};

export type Overview = { releases: Release[]; fleet: Installed[] };

export type Signed = { release: string; signature: string };

/** Where a release goes next; every stage needs a decision of its own. */
export function nextStage(stage: Stage): Stage | null {
  return stage === "ready"
    ? "test"
    : stage === "test"
      ? "pilot"
      : stage === "pilot"
        ? "all"
        : null;
}

export function stoppable(stage: Stage) {
  return stage !== "stopped";
}

type Package = { platform: string; name: string; size: number };

export type Upload<F> = {
  signed: Signed;
  version: string;
  files: { platform: string; file: F }[];
};

/**
 * The chosen files belong together: one signed description and every installer it names. The
 * server checks the signature; this only finds a mistake before a long upload.
 */
export function matchFiles<F extends { name: string; size: number }>(
  description: string,
  chosen: F[],
): Upload<F> | "description" | { missing: string } {
  let signed: Signed;
  let release: { version: string; packages: Package[] };
  try {
    signed = JSON.parse(description);
    release = JSON.parse(signed.release);
  } catch {
    return "description";
  }
  if (typeof signed.signature !== "string" || !Array.isArray(release?.packages))
    return "description";
  const files = [];
  for (const { platform, name, size } of release.packages) {
    const file = chosen.find((one) => one.name === name && one.size === size);
    if (!file) return { missing: name };
    files.push({ platform, file });
  }
  return { signed, version: release.version, files };
}

export const RING = "agent.ring";
export type PolicyValue = {
  level: "tenant" | "site" | "group";
  scope_id: string;
  key: string;
  value: number;
};
