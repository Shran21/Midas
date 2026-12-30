# Szervercsomagok / Server packages

[English](#english)

## Magyar

Itt van a MIDAS-szerver Linux-csomagjainak anyaga: a systemd-unit, a telepítő utáni szkriptek, a beállítási minta és az `install-server.sh`. Az üzemeltetői leírás a [telepítés Linuxra](../../docs/telepites-linux.md).

A csomagok és a tároló a repó gyökeréből készülnek, Linuxon, Dockerrel:

```bash
cargo install --locked cargo-deb@3.8.0 cargo-generate-rpm@0.21.1
pnpm install --frozen-lockfile && pnpm build
python .github/scripts/build-packages.py --output target/packages
python .github/scripts/build-repository.py --packages target/packages --output target/repository --key <ujjlenyomat>
```

A programok Rocky Linux 9 konténerben fordulnak, így legfeljebb a 2.34-es glibc kell hozzájuk. A `build-repository.py` a hívó GnuPG-kulcsával írja alá az apt- és a dnf-tárolót; a titkos kulcs nem hagyja el a GnuPG-t. A korábbi verziók csomagjai maradjanak a mappában, mert a visszalépéshez kellenek.

A Windows-telepítő ([leírás](../../docs/telepites-windows.md)) forrása a `windows/` mappában van. Windowson, a Visual Studio 2022-vel és a WiX Toolset v3-mal készül; a build semmit sem telepít. A `--signing` kapcsolóval [aláírva](../../docs/kodalairas.md) készül:

```powershell
pnpm build
cargo build --release --locked -p midas-server --bins
python .github/scripts/build-windows-setup.py --programs target/release --output target/midas-server-setup.exe
```

## English

This folder has the material of the MIDAS server's Linux packages: the systemd unit, the post-install scripts, the sample settings and `install-server.sh`. The operator's guide is [installation on Linux](../../docs/telepites-linux.md#english).

Packages and repository are made from the repository root, on Linux with Docker, with the commands above. The programs are compiled in a Rocky Linux 9 container, so they need glibc 2.34 at most. `build-repository.py` signs the apt and dnf repositories with a key from the caller's GnuPG; the private key never leaves GnuPG. Keep the packages of earlier versions in the folder, because going back needs them.

The source of the Windows installer ([description](../../docs/telepites-windows.md#english)) is in `windows/`. It is built on Windows with Visual Studio 2022 and WiX Toolset v3, with the commands above; building installs nothing. With `--signing` it is built [signed](../../docs/kodalairas.md#english).
