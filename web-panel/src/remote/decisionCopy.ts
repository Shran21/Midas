const hu = {
  title: "Felügyelet nélküli kapcsolat",
  intro:
    "Üres szerveres munkamenethez, az ügyfél és a szerver engedélyével, a karbantartási időablakban. Az ellenőrzés nem indít kapcsolatot.",
  mode: "Vezérlés módja",
  normal: "Normál",
  admin: "Rendszergazdai",
  uac: "Az üres munkamenet a bejelentkező képernyőt mutatja, ezért a kapcsolat az UAC-kezelés jogával indul.",
  needsUac:
    "Az üres munkamenet csak a bejelentkező képernyőt mutatja; ehhez az UAC-kezelés joga is szükséges.",
  reason: "Művelet indoklása",
  reasonHint:
    "Rövid indoklás egy sorban, legfeljebb 512 UTF-8 bájt. Ne adj meg jelszót vagy más titkot.",
  invalidReason: "Adj meg rövid, egysoros indoklást.",
  check: "Hozzáférés ellenőrzése",
  checking: "Ellenőrzés…",
  start: "Kapcsolat indítása",
  starting: "Kapcsolat indítása…",
  busy: "A gépen már folyamatban van egy távsegítés vagy kérés. Próbáld újra később.",
  eligible:
    "Az aktuális feltételek megfelelnek a felügyelet nélküli kapcsolathoz. Kapcsolat még nem indult.",
  consent:
    "A célon felhasználó van jelen. Helyi jóváhagyás szükséges; felügyelet nélküli kapcsolat nem indítható.",
  expired: "Az ellenőrzés lejárt. A folytatáshoz új ellenőrzés szükséges.",
  denied:
    "Nincs megfelelő jogosultság, vagy a szabályzat és a karbantartási időablak nem engedélyezi ezt a műveletet.",
  unavailable:
    "A cél állapota megváltozott vagy nem ellenőrizhető. Kérd le újra a munkameneteket.",
  failed: "A művelet nem sikerült. Próbáld újra.",
  fresh:
    "Friss passkey-hitelesítés szükséges. Utána kérd le és jelöld ki újra a célmunkamenetet.",
  authenticate: "Személyazonosság megerősítése",
};
const en: Record<keyof typeof hu, string> = {
  title: "Unattended connection",
  intro:
    "For a vacant server session, when the customer and server policies allow it, within the maintenance window. The check does not start a connection.",
  mode: "Control mode",
  normal: "Normal",
  admin: "Administrative",
  uac: "A vacant session shows the sign-in screen, so the connection starts with the right to handle UAC prompts.",
  needsUac:
    "A vacant session shows only the sign-in screen, which also needs the right to handle UAC prompts.",
  reason: "Reason for the operation",
  reasonHint:
    "A short single-line reason, up to 512 UTF-8 bytes. Do not include passwords or other secrets.",
  invalidReason: "Enter a short, single-line reason.",
  check: "Check access",
  checking: "Checking…",
  start: "Start connection",
  starting: "Starting connection…",
  busy: "Remote support or a request is already in progress on this device. Try again later.",
  eligible:
    "Current conditions permit unattended access. No connection has been started.",
  consent:
    "A user is present in the target session. Local approval is required; unattended access is not permitted.",
  expired: "This check has expired. Check again before continuing.",
  denied:
    "Permissions, policy or the maintenance window do not allow this operation.",
  unavailable:
    "The target changed or could not be verified. Fetch sessions again.",
  failed: "The operation failed. Try again.",
  fresh:
    "Fresh passkey authentication is required. Afterwards, fetch sessions and select the target again.",
  authenticate: "Confirm identity",
};
export const decisionCopy = { hu, en };
