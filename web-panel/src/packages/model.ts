export type Format = "msi" | "exe";
export type PackageView = {
  id: string;
  name: string;
  version: string;
  format: Format;
  signer: string;
  arguments: string[];
  success_codes: number[];
  product_code: string;
  detect_name: string;
  detect_version: string;
  size: number;
  sha256: string | null;
  update_id: string | null;
  status: "uploading" | "ready" | "archived";
  operator: string;
  created_at: number;
};
export type NewPackage = {
  name: string;
  version: string;
  format: Format;
  signer: string;
  unsigned: boolean;
  arguments: string[];
  success_codes: number[];
  detect_name: string;
  detect_version: string;
  size: number;
};

/** The server takes parts of exactly this size, except for the last one. */
export const PART = 8 * 1024 * 1024;

export type Draft = {
  name: string;
  version: string;
  signer: string;
  unsigned: boolean;
  /** One argument a line, so none has to be quoted. */
  arguments: string;
  codes: string;
  detectName: string;
  detectVersion: string;
};

export const emptyDraft: Draft = {
  name: "",
  version: "",
  signer: "",
  unsigned: false,
  arguments: "",
  codes: "",
  detectName: "",
  detectVersion: "",
};

export function formatOf(file: string): Format | null {
  const ending = file.toLowerCase().split(".").pop();
  return ending === "msi" || ending === "exe" ? ending : null;
}

const lines = (text: string) =>
  text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);

export type Problem =
  | "file"
  | "name"
  | "signer"
  | "arguments"
  | "codes"
  | "detection";

/** What the server gets, or the first thing it would refuse. */
export function newPackage(
  draft: Draft,
  file: { name: string; size: number } | null,
): NewPackage | Problem {
  const format = file && formatOf(file.name);
  if (!file || !format || file.size === 0) return "file";
  if (!draft.name.trim() || !draft.version.trim()) return "name";
  if (!draft.signer.trim() && !draft.unsigned) return "signer";
  const given = lines(draft.arguments);
  if (format === "msi" && given.some((one) => !/^[A-Z0-9_.]+=/.test(one)))
    return "arguments";
  const codes = draft.codes.split(/[\s,;]+/).filter(Boolean);
  if (codes.some((code) => !/^-?\d{1,10}$/.test(code))) return "codes";
  const exe = format === "exe";
  if (exe && (!draft.detectName.trim() || !draft.detectVersion.trim()))
    return "detection";
  return {
    name: draft.name.trim(),
    version: draft.version.trim(),
    format,
    signer: draft.unsigned ? "" : draft.signer.trim(),
    unsigned: draft.unsigned,
    arguments: given,
    success_codes: codes.map(Number),
    detect_name: exe ? draft.detectName.trim() : "",
    detect_version: exe ? draft.detectVersion.trim() : "",
    size: file.size,
  };
}

/** The parts of a file as [start, end) offsets. */
export function parts(size: number): [number, number][] {
  return Array.from({ length: Math.ceil(size / PART) }, (_, index) => [
    index * PART,
    Math.min(size, (index + 1) * PART),
  ]);
}
