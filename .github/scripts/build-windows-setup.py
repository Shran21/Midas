"""Builds the Windows server installer: an MSI with the server, PostgreSQL 18 and the eturnal
relay's own installer, wrapped into one setup.exe together with the Visual C++ runtime.

    build-windows-setup.py --programs target/release --output <file> [--components previous]
                           [--signing <settings>]

Needs WiX Toolset v3 and Visual Studio 2022, whose redistributable goes into the setup. It only
builds; nothing is installed.
"""

import argparse
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import zipfile

import signing
from download import fetch

POSTGRES = "https://get.enterprisedb.com/postgresql/postgresql-{}-windows-x64-binaries.zip"
RELAY = "https://eturnal.net/download/windows/eturnal-{}-x64.exe"
# Neither publisher signs these files, so only exactly these are taken. The previous set is
# there to try an upgrade of all parts at once.
COMPONENTS = {
    "current": {
        "postgres": ("18.7-4", "c9bf7cec5fc3943bd89a3212db22d23394b1b14fa021432395bd1cbd05e77347"),
        "relay": ("1.12.3", "e42c0881c5636ff1a6d53bfbc526c77274f3699738ac148ab4a82856b1be3903"),
    },
    "previous": {
        "postgres": ("18.6-5", "e2246ba91d22345bc3d017586c09ede52d9df180b1eeb480f050445f1cad84e2"),
        "relay": ("1.12.2", "d4cc716c9aa9074927aea847e9657b54e4c7a3e66fe35550eb246c9b29f02dd4"),
    },
}

arguments = argparse.ArgumentParser()
arguments.add_argument("--programs", type=pathlib.Path, required=True)
arguments.add_argument("--output", type=pathlib.Path, required=True)
arguments.add_argument("--source", type=pathlib.Path, default=pathlib.Path("."))
arguments.add_argument("--downloads", type=pathlib.Path, default=pathlib.Path("target/downloads"))
arguments.add_argument("--components", choices=COMPONENTS, default="current")
arguments.add_argument("--signing", type=pathlib.Path, help="settings of signing.py; without them nothing is signed")
options = arguments.parse_args()
source, programs = options.source.resolve(), options.programs.resolve()
packaging = source / "server/packaging"
chosen = COMPONENTS[options.components]
signer = signing.Signer(options.signing) if options.signing else None
work = pathlib.Path(tempfile.mkdtemp(prefix="midas-setup-"))
# PowerShell 7 hands down a module path that Windows PowerShell cannot load its own modules from.
os.environ.pop("PSModulePath", None)
wix = pathlib.Path(os.environ.get("WIX", r"C:\Program Files (x86)\WiX Toolset v3.14")) / "bin"


def run(*command):
    subprocess.run([str(part) for part in command], check=True)


def download(url, expected):
    options.downloads.mkdir(parents=True, exist_ok=True)
    file = options.downloads / url.rsplit("/", 1)[1]
    if not file.exists():
        with open(file, "w+b") as target:
            fetch(url, target)
    with open(file, "rb") as content:
        found = hashlib.file_digest(content, "sha256").hexdigest()
    if found != expected:
        file.unlink()
        raise SystemExit(f"{file.name} is not the expected file: {found}")
    return file.resolve()


def postgres():
    """Only what the server needs: programs, libraries and shared files."""
    version, checksum = chosen["postgres"]
    archive = download(POSTGRES.format(version), checksum)
    target = work / "postgres"
    with zipfile.ZipFile(archive) as package:
        for member in package.infolist():
            path = pathlib.PurePosixPath(member.filename)
            if path.parts[:2] not in [("pgsql", "bin"), ("pgsql", "lib"), ("pgsql", "share")]:
                continue
            if member.is_dir() or path.suffix in (".pdb", ".lib"):
                continue
            output = target.joinpath(*path.parts[1:]).resolve()
            if not output.is_relative_to(target.resolve()):
                raise SystemExit("unsafe archive path")
            output.parent.mkdir(parents=True, exist_ok=True)
            with package.open(member) as content, output.open("wb") as file:
                shutil.copyfileobj(content, file)
    control = work / "pg_ctl.exe"
    shutil.move(target / "bin/pg_ctl.exe", control)
    return target, control


def runtime():
    """Visual Studio's redistributable; its publisher is checked, its version ends up in the setup."""
    finder = pathlib.Path(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe")
    studio = subprocess.run([str(finder), "-latest", "-products", "*", "-property", "installationPath"],
                            capture_output=True, text=True, check=True).stdout.strip()
    found = sorted(pathlib.Path(studio, "VC/Redist/MSVC").glob("*/vc_redist.x64.exe"))
    if not found:
        raise SystemExit("Visual Studio has no vc_redist.x64.exe")
    script = (f"$f = '{found[-1]}'; $s = Get-AuthenticodeSignature $f; "
              "@{status = \"$($s.Status)\"; subject = $s.SignerCertificate.Subject; "
              "version = (Get-Item $f).VersionInfo.FileVersion} | ConvertTo-Json")
    about = json.loads(subprocess.run(["powershell", "-NoProfile", "-Command", script],
                                      capture_output=True, text=True, check=True).stdout)
    if about["status"] != "Valid" or "O=Microsoft Corporation" not in about["subject"]:
        raise SystemExit(f"the runtime is not Microsoft's: {about}")
    return found[-1], about["version"].strip()


def harvest(folder, group, directory, variable):
    file = work / f"{group}.wxs"
    run(wix / "heat.exe", "dir", folder, "-nologo", "-cg", group, "-dr", directory, "-srd", "-sreg",
        "-scom", "-ag", "-var", f"var.{variable}", "-out", file)
    return file


for program in ("midas-server.exe", "midas-setup.exe"):
    if any(library in (programs / program).read_bytes().lower() for library in (b"vcruntime140", b"msvcp140")):
        raise SystemExit(f"{program} needs the Visual C++ runtime")
if not (source / "web-panel/dist/index.html").exists():
    raise SystemExit("build the web panel first: pnpm build")
if signer:
    # Copies, so that the build's own files stay as they were compiled.
    (work / "programs").mkdir()
    signed = [shutil.copy(programs / name, work / "programs") for name in ("midas-server.exe", "midas-setup.exe")]
    signer.sign(*signed)
    programs = work / "programs"
version = next(line.split('"')[1] for line in (source / "Cargo.toml").read_text(encoding="utf-8").splitlines()
               if line.startswith("version = "))
notices = work / "THIRD-PARTY-NOTICES.txt"
subprocess.run([sys.executable, str(pathlib.Path(__file__).with_name("sbom.py")), "notices", "--output", str(notices),
                "--panel", "midas-server=x86_64-pc-windows-msvc"], check=True)
database, control = postgres()
relay = download(RELAY.format(chosen["relay"][0]), chosen["relay"][1])
redistributable, runtime_version = runtime()
web = source / "web-panel/dist"
sources = [packaging / "windows/midas-server.wxs", harvest(web, "WebFiles", "WebFolder", "Web"),
           harvest(database, "PostgresFiles", "PostgresFolder", "Postgres")]
defines = {"Version": version, "Programs": programs, "Packaging": packaging, "Relay": relay,
           "Notices": notices, "Licence": source / "LICENSE", "PgCtl": control, "Web": web, "Postgres": database}
run(wix / "candle.exe", "-nologo", "-arch", "x64", "-ext", "WixUtilExtension",
    *(f"-d{name}={value}" for name, value in defines.items()), "-out", f"{work}\\", *sources)
package = work / "midas-server.msi"
# ICE61: the version range of a major upgrade is deliberate; the others concern harvested files.
run(wix / "light.exe", "-nologo", "-spdb", "-ext", "WixUtilExtension", "-sice:ICE61", "-out", package,
    *(work / f"{pathlib.Path(file).stem}.wixobj" for file in sources))
if signer:
    signer.sign(package)
run(wix / "candle.exe", "-nologo", "-ext", "WixBalExtension", "-ext", "WixUtilExtension",
    f"-dVersion={version}", f"-dRuntime={redistributable}", f"-dRuntimeVersion={runtime_version}",
    f"-dPackage={package}", "-out", work / "setup.wixobj", packaging / "windows/setup.wxs")
options.output.parent.mkdir(parents=True, exist_ok=True)
run(wix / "light.exe", "-nologo", "-spdb", "-ext", "WixBalExtension", "-ext", "WixUtilExtension",
    "-out", options.output.resolve(), work / "setup.wixobj")
if signer:
    # The setup leaves a copy of its own engine behind for removal; that one needs a signature too.
    bundle, engine = options.output.resolve(), work / "engine.exe"
    run(wix / "insignia.exe", "-nologo", "-ib", bundle, "-o", engine)
    signer.sign(engine)
    run(wix / "insignia.exe", "-nologo", "-ab", engine, bundle, "-o", bundle)
    signer.sign(bundle)
shutil.rmtree(work)
print(f"{options.output} {version}: {options.output.stat().st_size >> 20} MiB, "
      f"PostgreSQL {chosen['postgres'][0]}, eturnal {chosen['relay'][0]}, runtime {runtime_version}, "
      f"{'signed by ' + signer.publisher if signer else 'not signed'}")
