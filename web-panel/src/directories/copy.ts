import type { Language } from "../i18n";
import type { Question } from "../tools/copy";

const hu = {
  kinds: { entra: "Entra ID", adfs: "AD FS", ldap: "Active Directory (LDAPS)" },
  title: "Címtárak a belépéshez",
  hint: "Aki az itt megadott tartománnyal lép be, a címtár saját bejelentkező oldalára jut. Hogy ott ki milyen szerepet kap, azt az ügyfél hozzáférései között, csoportonként kell megadni.",
  none: "Nincs beállított címtár.",
  customer: "Ügyfél",
  kind: "Fajta",
  domain: "Tartomány",
  issuer: "Kibocsátó (issuer)",
  issuerHint: {
    entra: "https://login.microsoftonline.com/<bérlőazonosító>/v2.0",
    adfs: "https://<AD FS neve>/adfs",
  },
  client: "Alkalmazásazonosító (client ID)",
  secret: "Titok (client secret)",
  ca: "Saját tanúsítványkiadó (PEM), ha nem nyilvános",
  callback: "Átirányítási cím, amelyet a címtárban be kell állítani:",
  add: "Címtár hozzáadása",
  added:
    "A címtár használható. Add meg az ügyfélnél, melyik csoport milyen szerepet kap.",
  wrong:
    "A címtár nem felelt meg: a kibocsátó, a tartomány vagy a tanúsítvány nem jó. A „common” cím nem használható.",
  taken: "Ezt a tartományt már egy másik címtár használja.",
  renew: "Új titok",
  renewed: "Az új titok mentve.",
  remove: "Eltávolítás",
  removed: "A címtár eltávolítva.",
  ask: (domain: string): Question => ({
    title: `Eltávolítod ezt a címtárat: ${domain}?`,
    text: "Akik ezen át léptek be, azonnal kijelentkeznek, és elvesztik az innen kapott szerepeiket.",
    action: "Eltávolítás",
  }),
  cancel: "Mégse",
  save: "Mentés",
  groupsTitle: "Szerepek címtárcsoportok szerint",
  groupsHint:
    "A csoport tagjai a következő belépésükkor kapják meg a szerepet, és akkor veszítik el, ha már nem tagok. A sor törlése azonnal visszavonja.",
  noSource:
    "Ehhez az ügyfélhez nincs címtár. Platformadminisztrátor adhat hozzá.",
  noMapping:
    "Egy csoport sem kap szerepet, ezért ebből a címtárból senki nem léphet be.",
  source: "Címtár",
  group: "Csoport",
  groupHint: {
    entra: "A csoport objektumazonosítója (Object ID), nem a neve.",
    adfs: "A csoport úgy, ahogy az AD FS a tokenbe írja, például CEG\\Technikusok.",
    ldap: "A csoport megkülönböztető neve (DN).",
  },
  badGroup: "Így nem adható meg. Entra ID-nál az objektumazonosító kell.",
  role: "Szerep",
  narrowed: "szűkített hatókör",
  map: "Szerep hozzárendelése",
  mapped: "A csoport a következő belépéstől megkapja a szerepet.",
  unmap: "Visszavonás",
  unmapped: "A szerep visszavonva.",
};

type DirectoryCopy = typeof hu;

const en: DirectoryCopy = {
  kinds: { entra: "Entra ID", adfs: "AD FS", ldap: "Active Directory (LDAPS)" },
  title: "Directories for signing in",
  hint: "Whoever signs in with a domain given here is taken to the directory's own sign-in page. Which role they get is set per group in the customer's access settings.",
  none: "No directory is set up.",
  customer: "Customer",
  kind: "Kind",
  domain: "Domain",
  issuer: "Issuer",
  issuerHint: {
    entra: "https://login.microsoftonline.com/<tenant ID>/v2.0",
    adfs: "https://<name of AD FS>/adfs",
  },
  client: "Application (client) ID",
  secret: "Client secret",
  ca: "Own certificate authority (PEM), when it is not public",
  callback: "Redirect address to set in the directory:",
  add: "Add directory",
  added:
    "The directory can be used. Set at the customer which group gets which role.",
  wrong:
    "The directory was not accepted: the issuer, domain or certificate is not right. The “common” address cannot be used.",
  taken: "Another directory already uses this domain.",
  renew: "New secret",
  renewed: "The new secret is saved.",
  remove: "Remove",
  removed: "The directory is removed.",
  ask: (domain) => ({
    title: `Remove this directory: ${domain}?`,
    text: "Everybody who signed in through it is signed out at once and loses the roles they got from it.",
    action: "Remove",
  }),
  cancel: "Cancel",
  save: "Save",
  groupsTitle: "Roles by directory group",
  groupsHint:
    "Members of the group get the role at their next sign-in and lose it at the first one after they leave the group. Deleting the row takes it back at once.",
  noSource:
    "This customer has no directory. A platform administrator can add one.",
  noMapping: "No group has a role, so nobody can sign in from this directory.",
  source: "Directory",
  group: "Group",
  groupHint: {
    entra: "The group's object ID, not its name.",
    adfs: "The group as AD FS writes it into the token, such as COMPANY\\Technicians.",
    ldap: "The distinguished name (DN) of the group.",
  },
  badGroup: "It cannot be given like this. Entra ID needs the object ID.",
  role: "Role",
  narrowed: "narrowed scope",
  map: "Give role",
  mapped: "The group has the role from the next sign-in on.",
  unmap: "Take back",
  unmapped: "The role is taken back.",
};

export const directoryCopy: Record<Language, DirectoryCopy> = { hu, en };
