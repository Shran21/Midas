"""Builds the Windows agent MSI with WiX v3. It only builds; nothing is installed.

    build-agent-msi.py --programs target/release --output <file> [--source <folder>] [--signing <settings>]
"""

import argparse
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

import signing

arguments = argparse.ArgumentParser()
arguments.add_argument("--programs", type=pathlib.Path, required=True)
arguments.add_argument("--output", type=pathlib.Path, required=True)
arguments.add_argument("--source", type=pathlib.Path, default=pathlib.Path("."))
arguments.add_argument("--signing", type=pathlib.Path, help="settings of signing.py; without them nothing is signed")
options = arguments.parse_args()
wix = pathlib.Path(os.environ.get("WIX", r"C:\Program Files (x86)\WiX Toolset v3.14")) / "bin"
if not (wix / "candle.exe").is_file():
    raise SystemExit(f"WiX Toolset v3 not found at {wix}")
signer = signing.Signer(options.signing) if options.signing else None
version = next(line.split('"')[1] for line in (options.source / "Cargo.toml").read_text(encoding="utf-8").splitlines()
               if line.startswith("version = "))
work = pathlib.Path(tempfile.mkdtemp(prefix="midas-msi-"))
# Copies, so that the build's own files stay as they were compiled.
programs = [pathlib.Path(shutil.copy(options.programs / name, work)) for name in ("midas-agent.exe", "midas-tray.exe")]
# CI machines have the Visual C++ runtime, a clean Windows does not; the programs must not need it.
for program in programs:
    if any(library in program.read_bytes().lower() for library in (b"vcruntime140", b"msvcp140")):
        raise SystemExit(f"{program.name} needs the Visual C++ runtime")
if signer:
    signer.sign(*programs)
options.output.parent.mkdir(parents=True, exist_ok=True)
subprocess.run([sys.executable, str(pathlib.Path(__file__).with_name("sbom.py")), "notices",
                "--output", str(work / "THIRD-PARTY-NOTICES.txt"), "midas-agent-windows=x86_64-pc-windows-msvc"], check=True)
subprocess.run([wix / "candle.exe", "-nologo", "-arch", "x64", "-ext", "WixUtilExtension", f"-dVersion={version}",
                f"-dAgentPath={programs[0]}", f"-dTrayPath={programs[1]}",
                f"-dNotices={work / 'THIRD-PARTY-NOTICES.txt'}", f"-dLicence={options.source / 'LICENSE'}", "-out", work / "agent.wixobj",
                options.source / "agent/agent-windows/installer/midas-agent.wxs"], check=True)
# ICE61: the package may also replace a newer agent, but only when that agent asked for it.
subprocess.run([wix / "light.exe", "-nologo", "-spdb", "-ext", "WixUtilExtension", "-sice:ICE61",
                "-out", options.output.resolve(), work / "agent.wixobj"], check=True)
if signer:
    signer.sign(options.output)
shutil.rmtree(work)
print(f"built {options.output} {version} ({options.output.stat().st_size // 1024} KiB)")
