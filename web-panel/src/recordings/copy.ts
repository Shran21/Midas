import type { Language } from "../i18n";

const hu = {
  title: "Felvételek",
  hint: "A felvétellel kért távsegítések képe. Jelszókéréskor a felvétel szünetel, ezért több részből állhat. Minden megtekintés az auditnaplóba kerül.",
  none: "Nincs felvétel.",
  by: (operator: string | null) => operator ?? "törölt kezelő",
  waiting:
    "Még a gépen van. A munkamenet után magától megérkezik, ha a gép kapcsolódik.",
  empty: "Nem maradt meg kép.",
  cut: "Megszakadt; a vége hiányozhat.",
  until: (day: string) => `Törlés: ${day}`,
  part: (number: number, after: string, length: string | null) =>
    `${number}. rész · kezdete ${after}${length ? ` · ${length}` : ""}`,
  watch: "Megnyitás",
  close: "Bezárás",
  film: (device: string) => `Felvétel: ${device}`,
  remove: "Törlés",
  confirm: (device: string) =>
    `Véglegesen törlöd ezt a felvételt: ${device}? Nem állítható vissza.`,
  really: "Végleges törlés",
  cancel: "Mégse",
  removed: "A felvétel törölve.",
};

type RecordingCopy = typeof hu;

const en: RecordingCopy = {
  title: "Recordings",
  hint: "The picture of remote support that was requested with recording. Recording pauses while a password is asked for, so there can be several parts. Every viewing goes into the audit log.",
  none: "There are no recordings.",
  by: (operator) => operator ?? "deleted operator",
  waiting:
    "Still on the device. It arrives by itself after the session, when the device is connected.",
  empty: "No picture was kept.",
  cut: "It was cut off; the end may be missing.",
  until: (day) => `Deleted on ${day}`,
  part: (number, after, length) =>
    `Part ${number} · from ${after}${length ? ` · ${length}` : ""}`,
  watch: "Open",
  close: "Close",
  film: (device) => `Recording: ${device}`,
  remove: "Delete",
  confirm: (device) =>
    `Delete this recording for good: ${device}? It cannot be restored.`,
  really: "Delete for good",
  cancel: "Cancel",
  removed: "The recording is deleted.",
};

export const recordingCopy: Record<Language, RecordingCopy> = { hu, en };
