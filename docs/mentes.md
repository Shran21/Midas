# Mentés és visszaállítás / Backup and restoration

[English](#english)

## Magyar

2026. december 30. · MIDAS-080 · SEC-02, SEC-06

A szerverről naponta egy titkosított mentés készül egy másik gépre. Ebből egy frissen telepített gép ugyanaz a szerver lesz: az agentek és a passkey-ek tovább működnek, a visszavont eszközök kint maradnak.

### Beállítás

1. Csatolj egy mappát, amely **másik gépen** van, például hálózati megosztást.
2. Írd be a [setup.toml](../server/packaging/setup.example.toml) fájlba, majd futtasd a `midas-setup install --config <fájl>` parancsot:

   ```toml
   [backup]
   folder = "/mnt/backup"      # Windowson például '\\nas\midas'
   at = "02:30"                # helyi idő
   daily = 14                  # ennyi nap és hét utolsó mentése marad meg
   weekly = 8
   ```

3. A parancs **egyszer** kiírja a helyreállító kulcsot és a szerver kulcsát, majd elkészíti az első mentést. A két kulcsot a szerveren kívül őrizd, két külön helyen. Nélkülük senki sem tud visszaállítani, a MIDAS fejlesztői sem.

A mentést Linuxon a `midas-backup.timer`, Windowson a `MIDAS\Backup` ütemezett feladat indítja. Kézzel: `midas-setup backup run`. Új helyreállító kulcs: `midas-setup backup key`; a korábbi mentésekhez a korábbi kulcs kell.

A megosztás jogai:

- A rendszergazdai fiók (root, illetve Windowson a gép fiókja) hozhat létre fájlt.
- A szerver fiókja a `revoked` almappába írhat. Windowsos megosztáson ez is a gép fiókja.
- A legjobb, ha a hely meglévő fájlt nem enged törölni és átírni. Ilyenkor a régi mentéseket ott kell ritkítani.

Ha a megosztás nincs csatolva, a mentés hibát jelez, és nem ír a helyi lemezre. Ezt a `revoked` mappáról ismeri fel, amelyet csak a `midas-setup install` hoz létre.

### Mi van benne?

| Benne van | Nincs benne |
| --- | --- |
| a teljes adatbázis | az adatbázis jelszavai (a gépé, új készül) |
| beállítások és `extra.env` | a relé titka (új készül) |
| az agentek CA-ja, a belépés, az audit és a TLS kulcsai | a helyreállító kulcs |
| csomagtár, Let’s Encrypt-fiók és -tanúsítvány | naplófájlok, [felvételek](felvetel.md) |

A mentés szabványos [age](https://age-encryption.org/v1)-fájl, benne tar-archívummal. A szerver csak titkosítani tudja, visszaolvasni nem. A tartalomjegyzéket a szerver audit-kulcsa írja alá, ezért kicserélt vagy módosított mentésből nem lehet visszaállítani. Szükség esetén a MIDAS nélkül is kibontható az `age` programmal:

```bash
age -d -i recovery.key midas-backup-midas.example.com-20261230T013000Z.age | tar -x
```

### Visszaállítás másik gépen

1. A régi szerver ne fusson, és később se induljon újra: ugyanazoknak az eszközöknek felelne.
2. Telepítsd a MIDAS ugyanolyan vagy újabb verzióját ([Linux](telepites-linux.md), [Windows](telepites-windows.md)), de ne futtasd a `midas-setup install` parancsot. A visszaállítás Linuxról Linuxra és Windowsról Windowsra kipróbált.
3. Csatold a mentések helyét, és tedd a helyreállító kulcsot egy fájlba. Ha a gép nyilvános címe vagy a mappái mások, készíts új `setup.toml` fájlt is; a `web_host` nem változhat.

   ```bash
   midas-setup restore --from /mnt/backup/midas-backup-….age --key-file recovery.key --signed-by "<a szerver kulcsa>" --config setup.toml
   ```

4. Irányítsd át a DNS-neveket az új gépre, és töröld a kulcsfájlt.
5. Jelentkezz be. A teljes platformra [vészleállítás](veszleallitas.md) érvényes: nézd át az eszközöket, a kezelőket és a szerepköröket, majd oldd fel.

### Mi történik a mentés óta eltelt idővel?

- **Visszavont eszközök.** A szerver minden visszavonást rögtön feljegyez a mentések mellé, a `revoked` mappába. A visszaállítás ezeket is alkalmazza. Ha a mappa hiányzik, a parancs megáll; csak a `--without-revoked` kapcsolóval megy tovább, és figyelmeztet.
- **Törölt ügyfelek.** A mentés után törölt ügyfél a visszaállítással visszatér. Töröld újra: [adatkezelés](adatkezeles.md#ha-egy-ügyfél-távozik).
- **Új eszközök.** A mentés után beiratkozott gépeket újra be kell iratkoztatni.
- **Kezelők.** A mentés utáni jogosultság-változás elvész, ezt kézzel kell átnézni. Az azóta elhasznált helyreállító kódok újra érvényesek; aki ilyet használt, készítsen újakat.
- **Folyamatban lévő munka.** A várakozó szkriptek, telepítések, újraindítások és tartományba léptetések visszavonódnak, mert azóta lefuthattak. Az ismétlődő szkriptek a következő időpontban folytatódnak.
- **Belépések és tokenek.** Minden munkamenet és fel nem használt regisztrációs token érvényét veszti.
- **Audit.** A visszaállítás minden ügyfél naplójába bekerül. A [külső ellenőrzőpontokkal](audit.md#visszaállított-szerver) látszik, mely bejegyzések vesztek el.

### Felügyelet

Az adminpanel Ügyfelek oldalán a platformadminisztrátor látja az utolsó mentést, a hibát és a fel nem jegyzett visszavonásokat. Ugyanezt mutatja a `midas-setup check`: 30 óránál régebbi mentésnél hibát jelez.

Negyedévente érdemes egy különálló gépen, a DNS átirányítása nélkül kipróbálni a visszaállítást. A próbagépet elszigetelt hálózaton futtasd, hogy ne küldjön riasztást, és utána töröld.

### Mit igazol a CI?

- **Hat Linux-rendszeren:** időzített mentés, kibontás az `age` hivatalos programjával, majd visszaállítás egy második gépen. Két valódi agent közül az ismert visszatér, a mentés után visszavont nem. Rossz szerverkulccsal a parancs semmit sem állít vissza.
- **Windows Server 2022-n és 2025-ön:** mentés ütemezett feladattal, a gép kiürítése, új telepítés és visszaállítás.
- **Az adatbázis-próbában:** a visszavonás, a tokenek, a munkamenetek, az ütemezett munka és az auditbizonyíték állapota.

Nem része: valódi hálózati megosztás, két fizikai gép, nyilvános DNS és Let’s Encrypt. Ezek a [végső ellenőrzésben](vegso-ellenorzes.md) vannak.

## English

December 30, 2026 · MIDAS-080 · SEC-02, SEC-06

Every day an encrypted backup of the server goes to another machine. It turns a freshly installed machine into the same server: agents and passkeys keep working, and revoked devices stay out.

### Setup

1. Mount a folder that is on **another machine**, such as a network share.
2. Put it into [setup.toml](../server/packaging/setup.example.toml) as shown above, then run `midas-setup install --config <file>`. `at` is local time; `daily` and `weekly` tell for how many days and weeks the last backup is kept.
3. The command shows the recovery key and the server's key **once**, then makes the first backup. Keep both keys outside the server, in two separate places. Without them nobody can restore anything, not even the developers of MIDAS.

On Linux `midas-backup.timer` starts the backup, on Windows the scheduled task `MIDAS\Backup`. By hand: `midas-setup backup run`. For a new recovery key: `midas-setup backup key`; earlier backups still need the earlier key.

Rights on the share:

- The administrator's account (root, or the machine's account on Windows) may create files.
- The server's account may write into the `revoked` subfolder. On a Windows share this is the machine's account as well.
- Best of all, the place does not let existing files be deleted or changed. Old backups then have to be thinned out there.

If the share is not mounted, the backup reports a failure and does not write to the local disk. It recognizes this by the `revoked` folder, which only `midas-setup install` creates.

### What is in it?

| Included | Not included |
| --- | --- |
| the whole database | the passwords of the database (they belong to the machine; new ones are made) |
| settings and `extra.env` | the secret of the relay (a new one is made) |
| the agents' CA and the keys for sign-in, audit and TLS | the recovery key |
| package library, Let’s Encrypt account and certificate | log files, [recordings](felvetel.md#english) |

A backup is a standard [age](https://age-encryption.org/v1) file with a tar archive inside. The server can only encrypt it, not read it again. The list of contents is signed with the server's audit key, so an exchanged or altered backup cannot be restored. If need be it opens without MIDAS as well, with the `age` program and the command above.

### Restoring on another machine

1. The old server must not run, nor start again later: it would answer to the same devices.
2. Install the same or a later version of MIDAS ([Linux](telepites-linux.md#english), [Windows](telepites-windows.md#english)), but do not run `midas-setup install`. Restoring is tried from Linux to Linux and from Windows to Windows.
3. Mount the place of the backups and put the recovery key into a file. If the machine's public address or folders differ, make a new `setup.toml` too; `web_host` cannot change. Then run the `midas-setup restore` command shown above.
4. Point the DNS names to the new machine and delete the key file.
5. Sign in. An [emergency stop](veszleallitas.md#english) holds for the whole platform: look through the devices, operators and roles, then lift it.

### What about the time since the backup?

- **Revoked devices.** The server notes every revocation beside the backups at once, in the `revoked` folder. Restoring applies these as well. If the folder is missing, the command stops; it goes on only with `--without-revoked`, and warns.
- **Deleted customers.** A customer deleted after the backup returns with the restoration. Delete it again: [data handling](adatkezeles.md#when-a-customer-leaves).
- **New devices.** Devices enrolled after the backup have to be enrolled again.
- **Operators.** Changes of rights made after the backup are lost and have to be reviewed by hand. Recovery codes used since are valid again; whoever used one should make new ones.
- **Work under way.** Waiting scripts, installations, restarts and domain joins are withdrawn, because they may have run since. Repeating scripts go on at their next time.
- **Sign-ins and tokens.** Every session and every unused enrollment token becomes invalid.
- **Audit.** The restoration is entered into the log of every customer. The [outside checkpoints](audit.md#a-restored-server) show which entries are lost.

### Supervision

On the Customers page of the admin panel the platform administrator sees the last backup, its failure and revocations that are not noted yet. `midas-setup check` shows the same; it reports a failure when the backup is older than 30 hours.

Try a restoration every quarter on a separate machine, without pointing the DNS there. Run it on an isolated network, so that it sends no alerts, and erase it afterwards.

### What does CI verify?

- **On six Linux systems:** a backup by the timer, opening it with the official `age` program, then restoring on a second machine. Of two real agents the known one returns, the one revoked after the backup does not. With a wrong server key the command restores nothing.
- **On Windows Server 2022 and 2025:** a backup by the scheduled task, emptying the machine, a new installation and restoring.
- **In the database trial:** the state of revocations, tokens, sessions, scheduled work and audit evidence.

Not covered: a real network share, two physical machines, public DNS and Let’s Encrypt. They are in the [final verification](vegso-ellenorzes.md#english).
