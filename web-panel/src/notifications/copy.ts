import type { Language } from "../i18n";
import type { Question } from "../tools/copy";
import type { Channel } from "./model";

type NotificationCopy = {
  title: string;
  hint: string;
  emails: string;
  emailsHint: string;
  badEmails: string;
  save: string;
  saved: string;
  channels: string;
  noChannels: string;
  add: string;
  kind: string;
  label: string;
  url: string;
  urlHint: string;
  badUrl: string;
  cancel: string;
  added: string;
  test: string;
  remove: string;
  removed: string;
  askRemove: (channel: Channel) => Question;
  tested: (label: string) => string;
  failed: (label: string, reason: string) => string;
  untested: string;
  lastOk: (at: string) => string;
  lastBad: (at: string, reason: string) => string;
  reasons: Record<string, string>;
};

export const notificationCopy: Record<Language, NotificationCopy> = {
  hu: {
    title: "Kit értesítsünk?",
    hint: "Minden új riasztásról egy üzenet megy az itt megadott címekre és csatornákra.",
    emails: "E-mail-címek",
    emailsHint:
      "Soronként egy, legfeljebb 20. Levél csak akkor megy ki, ha a szerveren be van állítva a levélküldés.",
    badEmails: "Legfeljebb 20 érvényes e-mail-cím adható meg.",
    save: "Címek mentése",
    saved: "A címek módosultak.",
    channels: "Teams- és Slack-csatornák",
    noChannels: "Még nincs csatorna.",
    add: "Új csatorna",
    kind: "Szolgáltatás",
    label: "Megnevezés",
    url: "Webhook címe",
    urlHint:
      "A cím titok: a szerver titkosítva tárolja, és később nem mutatja meg.",
    badUrl:
      "Ez nem a kiválasztott szolgáltatás webhookcíme. A teljes, https:// kezdetű címet másold be.",
    cancel: "Mégse",
    added: "A csatorna elkészült. Küldj rá próbaüzenetet.",
    test: "Próbaüzenet",
    remove: "Törlés",
    removed: "A csatorna törölve.",
    askRemove: ({ label }) => ({
      title: `Csatorna törlése: ${label}`,
      text: "Ide többé nem megy riasztás, a még várakozó üzenetek sem.",
      action: "Törlés",
    }),
    tested: (label) => `A próbaüzenet megérkezett: ${label}.`,
    failed: (label, reason) =>
      `A próbaüzenet nem ment át (${label}): ${reason}`,
    untested: "még nincs kipróbálva",
    lastOk: (at) => `sikeres próba: ${at}`,
    lastBad: (at, reason) => `sikertelen próba: ${at} – ${reason}`,
    reasons: {
      refused: "a szolgáltató elutasította; a webhook törölt vagy hibás lehet",
      throttled: "a szolgáltató túl sok üzenetet kapott, próbáld később",
      server_error: "a szolgáltatónál hiba van, próbáld később",
      connect: "a szerver nem érte el a szolgáltatót",
      tls: "a biztonságos kapcsolat nem jött létre",
      timeout: "a szolgáltató nem válaszolt időben",
    },
  },
  en: {
    title: "Who gets notified?",
    hint: "One message about every new alert goes to the addresses and channels given here.",
    emails: "Email addresses",
    emailsHint:
      "One a line, at most 20. Emails are sent only if sending is set up on the server.",
    badEmails: "At most 20 valid email addresses can be given.",
    save: "Save addresses",
    saved: "The addresses are changed.",
    channels: "Teams and Slack channels",
    noChannels: "No channel yet.",
    add: "New channel",
    kind: "Service",
    label: "Name",
    url: "Webhook address",
    urlHint:
      "The address is a secret: the server stores it encrypted and never shows it again.",
    badUrl:
      "This is not a webhook address of the chosen service. Paste the whole address, starting with https://.",
    cancel: "Cancel",
    added: "The channel is ready. Send a test message to it.",
    test: "Test message",
    remove: "Delete",
    removed: "The channel is deleted.",
    askRemove: ({ label }) => ({
      title: `Delete channel: ${label}`,
      text: "No more alerts go there, not even those still waiting.",
      action: "Delete",
    }),
    tested: (label) => `The test message arrived: ${label}.`,
    failed: (label, reason) =>
      `The test message did not get through (${label}): ${reason}`,
    untested: "not tried yet",
    lastOk: (at) => `successful test: ${at}`,
    lastBad: (at, reason) => `failed test: ${at} – ${reason}`,
    reasons: {
      refused: "the service refused it; the webhook may be deleted or wrong",
      throttled: "the service got too many messages, try later",
      server_error: "the service has a problem, try later",
      connect: "the server could not reach the service",
      tls: "no secure connection could be made",
      timeout: "the service did not answer in time",
    },
  },
};
