export type Provider = {
  id: string;
  tenant_id: string;
  tenant_name: string;
  kind: "entra" | "adfs" | "ldap";
  domain: string;
  issuer: string | null;
  client_id: string | null;
  created_at: number;
};

export type NewProvider = {
  tenant: string;
  kind: "entra" | "adfs";
  domain: string;
  issuer: string;
  client_id: string;
  client_secret: string;
  ca_pem: string | null;
};

export type Source = Pick<Provider, "id" | "kind" | "domain">;

export type GroupMapping = {
  id: string;
  directory_id: string;
  group: string;
  role_id: string;
  role_name: string;
  narrowed: boolean;
};

export type DirectoryGroups = { sources: Source[]; mappings: GroupMapping[] };

/** What the provider's page sent back, or `null` when this is no such visit. */
export function returned(hash: string) {
  if (!hash.startsWith("#oidc=")) return null;
  const match = /^#oidc=([0-9a-f]{64})&([A-Za-z0-9\-._~+/=*!]{1,8192})$/.exec(
    hash,
  );
  return { state: match?.[1] ?? "", code: match?.[2] ?? "" };
}

/** Entra ID knows its groups by number only; a name would never match. */
export function groupFits(kind: Source["kind"], group: string) {
  const text = group.trim();
  if (kind === "entra")
    return /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(text);
  return text.length >= 3 && text.length <= 500;
}

/** Only an address of the web over TLS may take the browser away from here. */
export function elsewhere(url: string) {
  try {
    return new URL(url).protocol === "https:" ? url : null;
  } catch {
    return null;
  }
}
