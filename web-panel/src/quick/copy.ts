import type { Language } from "../i18n";

const hu = {
  title: "Gyorssegítség",
  hint: "Olyan Windows-gépre, amelyen nincs agent. A felhasználó letölti és elindítja a programot, majd bediktálja a kódot. Telepíteni nem kell, és ő dönt, mielőtt bármit látnál.",
  link: "Ezt a címet add meg neki:",
  copy: "Cím másolása",
  copied: "A cím a vágólapon van.",
  notCopied: "A másolás nem sikerült; jelöld ki kézzel.",
  code: "A felhasználó kódja",
  placeholder: "123 456 789",
  start: "Kapcsolódás",
  bad: "A kód kilenc számjegy.",
  unknown:
    "Ilyen kód most nincs. Egyeztesd a számokat a felhasználóval; a kód tíz percig él, és csak egyszer használható.",
  many: "Túl sok próbálkozás. Várj tíz percet.",
};

type QuickCopy = typeof hu;

const en: QuickCopy = {
  title: "Quick support",
  hint: "For a Windows computer without an agent. The user downloads and starts the program, then tells you the code. Nothing is installed, and they decide before you can see anything.",
  link: "Give them this address:",
  copy: "Copy address",
  copied: "The address is on the clipboard.",
  notCopied: "Copying failed; select it by hand.",
  code: "The user's code",
  placeholder: "123 456 789",
  start: "Connect",
  bad: "The code has nine digits.",
  unknown:
    "There is no such code now. Check the digits with the user; a code lives for ten minutes and works once.",
  many: "Too many tries. Wait ten minutes.",
};

export const quickCopy: Record<Language, QuickCopy> = { hu, en };
