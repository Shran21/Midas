# Értesítés telefonra és böngészőbe / Notifications on phones and browsers

[English](#english)

## Magyar

MIDAS-094 · A kezelő telefonja vagy böngészője riasztáskor akkor is szól, ha a MIDAS nincs megnyitva. **Valódi Androidon és iPhone-on még nem próbáltuk ki**; a [végső ellenőrzés](vegso-ellenorzes.md) része.

### Bekapcsolás

A **Munkamenetek** oldal „Értesítések ezen az eszközön” kártyáján, eszközönként:

- **Android, Windows, Mac, Linux:** a Bekapcsolás gomb, majd a böngésző kérdésénél Engedélyezés. Telepíteni nem kell.
- **iPhone és iPad (iOS 16.4-től):** előbb Safariban Megosztás → Főképernyőhöz adás, majd a kezdőképernyőről megnyitott MIDAS-ban a Bekapcsolás gomb. Az Apple [csak így engedi](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/).

Eszközönként választható, hogy csak a kritikus riasztás, vagy a figyelmeztetés is szóljon. A **Próbaértesítés** gomb megmutatja, működik-e. Kezelőnként tíz eszköz lehet.

### Mi látszik az értesítésben?

Alapból csak a súlyosság és az ügyfél neve, mert az értesítés **zárolt képernyőn is olvasható**. A gép neve és a hiba oka külön kapcsolható be. Az értesítésre koppintva az ügyfél riasztásai nyílnak meg.

### Ki kap értesítést?

Csak az, aki a riasztást a panelen is láthatná (`monitor.read` arra a gépre). Ezt a szerver **küldéskor** ellenőrzi: aki közben elvesztette a jogát, vagy akinek a fiókját letiltották, nem kap többet. Egy riasztásról egyszer szól; ha figyelmeztetésből kritikus lesz, a csak kritikusra váró eszközök is megkapják. A közben megoldott vagy egy óránál régebbi riasztásról nem szól.

Az értesítés kiegészíti az e-mailt és a Teams- vagy Slack-csatornát, nem helyettesíti: a telefon gyártója késleltetheti, és a felhasználó elnémíthatja.

### Adatvédelem és üzembe helyezés

- Az értesítés a böngésző gyártójának szolgáltatásán át érkezik (Google, Apple, Mozilla vagy Microsoft). A tartalom végig titkosított ([RFC 8291](https://www.rfc-editor.org/rfc/rfc8291)); a gyártó azt látja, hogy melyik eszköz mikor kapott üzenetet a szerverről.
- A szerver csak ennek a négy szolgáltatásnak a címére küld. Kifelé HTTPS-en el kell érnie: `fcm.googleapis.com`, `*.push.apple.com`, `*.push.services.mozilla.com`, `*.notify.windows.com`.
- Az eszköz címe titkosítva van tárolva. A kikapcsolt vagy az eszközről eltávolított feliratkozást a szerver törli.
- Beállítani nem kell semmit: a szerver a saját aláíró kulcsát az első használatkor készíti el. A kulcs a mentésben benne van, ezért visszaállítás után az eszközök feliratkozva maradnak.

### Ellenőrzés

A titkosítás az RFC mintapéldájával egyezik. Adatbázis-próba utánzott szolgáltatóval és az üzeneteket megnyitó böngészőkkel: súlyosság, részletek, jog nélküli kolléga, idegen ügyfél, elvesztett jog, eltávolított eszköz, újraküldés, aláírás.

## English

MIDAS-094 · An operator's phone or browser tells about alerts even while MIDAS is not open. **It has not been tried on a real Android phone and iPhone yet**; that is part of the [final verification](vegso-ellenorzes.md#english).

### Turning it on

On the card “Notifications on this device” of the **Sessions** page, for each device:

- **Android, Windows, Mac, Linux:** the button Turn on, then Allow when the browser asks. Nothing has to be installed.
- **iPhone and iPad (from iOS 16.4):** first Share → Add to Home Screen in Safari, then Turn on in the MIDAS opened from the Home Screen. Apple [allows it only this way](https://webkit.org/blog/13878/web-push-for-web-apps-on-ios-and-ipados/).

Each device can be set to tell only about critical alerts or about warnings too. The button **Test notification** shows whether it works. An operator can have ten devices.

### What does a notification show?

By default only the severity and the customer's name, because it **can be read on a locked screen**. The name of the device and the cause can be turned on separately. Tapping it opens the customer's alerts.

### Who gets one?

Only somebody who could see the alert in the panel too (`monitor.read` for that device). The server checks this **when it sends**: whoever lost the right meanwhile, or whose account was disabled, hears nothing more. An alert is told once; when a warning becomes critical, devices waiting only for critical ones hear of it too. Alerts solved meanwhile or older than an hour are not told.

Notifications add to email and Teams or Slack channels and do not replace them: the maker of the phone can delay them, and the user can mute them.

### Data protection and putting it into service

- Notifications travel through the service of the browser's maker (Google, Apple, Mozilla or Microsoft). The content is encrypted all the way ([RFC 8291](https://www.rfc-editor.org/rfc/rfc8291)); the maker sees which device got a message from the server and when.
- The server sends only to these four services. It has to reach them over HTTPS: `fcm.googleapis.com`, `*.push.apple.com`, `*.push.services.mozilla.com`, `*.notify.windows.com`.
- A device's address is stored encrypted. The server deletes subscriptions that were turned off or removed from the device.
- Nothing has to be configured: the server makes its own signing key when it is needed first. The key is part of the backup, so devices stay subscribed after a restore.

### Verification

The encryption matches the example of the RFC. Database trial with a stand-in service and browsers that open the messages: severity, details, a colleague without the right, another customer, a lost right, a removed device, sending again, the signature.
