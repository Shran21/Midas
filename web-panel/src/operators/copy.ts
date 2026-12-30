import type { Language } from "../i18n";
import type { Question } from "../tools/copy";
import type { Account, Step } from "./model";

type OperatorCopy = {
  title: string;
  hint: string;
  disabled: string;
  admin: string;
  directory: string;
  self: string;
  passkeys: (count: number) => string;
  steps: Record<Step, string>;
  ask: (step: Step, account: Account) => Question;
  forget: string;
  forgetHint: string;
  done: Record<Step, string>;
  codes: string;
  cancel: string;
};

export const operatorCopy: Record<Language, OperatorCopy> = {
  hu: {
    title: "Kezelői fiókok",
    hint: "Kilépő kezelő fiókját itt tiltsd le: minden munkamenete és távsegítése azonnal véget ér, és egyik ügyfélhez sem fér hozzá.",
    disabled: "letiltva",
    admin: "platformadminisztrátor",
    directory: "címtárból",
    self: "saját fiók",
    passkeys: (count) => (count ? `${count} passkey` : "nincs passkey"),
    steps: {
      disable: "Letiltás",
      enable: "Engedélyezés",
      promote: "Platformadmin legyen",
      demote: "Platformadmin-jog elvétele",
      recover: "Új helyreállító kódok",
    },
    ask: (step, { display_name: name }) => ({
      title: {
        disable: `${name} letiltása`,
        enable: `${name} engedélyezése`,
        promote: `${name} platformadminisztrátor legyen?`,
        demote: `${name} platformadmin-jogának elvétele`,
        recover: `Új helyreállító kódok: ${name}`,
      }[step],
      text: {
        disable:
          "Minden munkamenete azonnal véget ér, és nem tud újra belépni. A platformadmin-joga is megszűnik. Ügyfeleknél lévő szerepei megmaradnak, de hatástalanok.",
        enable:
          "Újra beléphet a meglévő passkey-ével, és visszakapja az ügyfeleknél lévő szerepeit.",
        promote:
          "Új ügyfeleket és kezelőket hozhat létre, fiókokat tilthat le, agentkiadásokat adhat ki, és az egész platformot leállíthatja.",
        demote:
          "Az ügyfeleknél lévő szerepei megmaradnak. A munkamenetei véget érnek.",
        recover:
          "A korábbi kódok és a munkamenetei érvényüket vesztik. Az új kódokat csak egyszer látod; biztonságos úton add át, és győződj meg róla, hogy tényleg ő kéri.",
      }[step],
      action: {
        disable: "Letiltás",
        enable: "Engedélyezés",
        promote: "Jog megadása",
        demote: "Jog elvétele",
        recover: "Új kódok",
      }[step],
    }),
    forget: "A passkey-ek törlése",
    forgetHint: "Elveszett vagy ellopott eszköznél jelöld be.",
    done: {
      disable: "A fiók le van tiltva.",
      enable: "A fiók újra használható.",
      promote: "A kezelő mostantól platformadminisztrátor.",
      demote: "A platformadmin-jog megszűnt.",
      recover: "Elkészültek az új kódok.",
    },
    codes: "Helyreállító kódok, csak most láthatók",
    cancel: "Mégse",
  },
  en: {
    title: "Operator accounts",
    hint: "Disable the account of an operator who leaves here: all their sessions and remote support end at once, and they can reach no customer.",
    disabled: "disabled",
    admin: "platform administrator",
    directory: "from a directory",
    self: "your account",
    passkeys: (count) =>
      count === 1 ? "1 passkey" : count ? `${count} passkeys` : "no passkey",
    steps: {
      disable: "Disable",
      enable: "Enable",
      promote: "Make platform administrator",
      demote: "Remove platform administration",
      recover: "New recovery codes",
    },
    ask: (step, { display_name: name }) => ({
      title: {
        disable: `Disable ${name}`,
        enable: `Enable ${name}`,
        promote: `Make ${name} a platform administrator?`,
        demote: `Remove platform administration from ${name}`,
        recover: `New recovery codes: ${name}`,
      }[step],
      text: {
        disable:
          "All their sessions end at once and they cannot sign in again. Platform administration ends too. Their roles at customers stay, without effect.",
        enable:
          "They can sign in again with the passkey they have, and get back their roles at customers.",
        promote:
          "They can create customers and operators, disable accounts, publish agent releases and stop the whole platform.",
        demote: "Their roles at customers stay. Their sessions end.",
        recover:
          "The earlier codes and their sessions become invalid. You see the new codes only once; hand them over safely, and make sure it is really them who asks.",
      }[step],
      action: {
        disable: "Disable",
        enable: "Enable",
        promote: "Give the right",
        demote: "Remove the right",
        recover: "New codes",
      }[step],
    }),
    forget: "Delete the passkeys",
    forgetHint: "Tick this when a device was lost or stolen.",
    done: {
      disable: "The account is disabled.",
      enable: "The account can be used again.",
      promote: "The operator is a platform administrator now.",
      demote: "Platform administration is removed.",
      recover: "The new codes are ready.",
    },
    codes: "Recovery codes, shown only now",
    cancel: "Cancel",
  },
};
