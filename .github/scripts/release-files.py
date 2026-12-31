"""The parts of the release workflow that are more than one command.

    release-files.py ready               refuses a release that would lack a key or a signature
    release-files.py lists <folder>      bills of materials and licence texts
    release-files.py windows <folder>    installers of the server and the agent, and the program for quick support
    release-files.py sums <folder>       SHA256SUMS over everything there
"""

import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys

import signing

SCRIPTS = pathlib.Path(__file__).resolve().parent
RUST = {
    "midas-server-linux": ("midas-server", "x86_64-unknown-linux-gnu"),
    "midas-server-windows": ("midas-server", "x86_64-pc-windows-msvc"),
    "midas-agent-linux": ("midas-agent-linux", "x86_64-unknown-linux-gnu"),
    "midas-agent-linux-desktop": ("midas-agent-linux-desktop", "x86_64-unknown-linux-gnu"),
    "midas-agent-windows": ("midas-agent-windows", "x86_64-pc-windows-msvc"),
}


def version():
    return next(line.split('"')[1] for line in pathlib.Path("Cargo.toml").read_text(encoding="utf-8").splitlines()
                if line.startswith("version = "))


def script(name, *arguments):
    subprocess.run([sys.executable, str(SCRIPTS / name), *(str(one) for one in arguments)], check=True)


def ready():
    tag = os.environ.get("TAG", "")
    if not tag:
        print("a trial: nothing is published")
        return
    problems = []
    if tag != f"v{version()}":
        problems.append(f"the tag {tag} does not belong to version {version()}")
    if not os.environ.get("MIDAS_RELEASE_KEYS"):
        problems.append("MIDAS_RELEASE_KEYS is not set: the agents could never be updated")
    if not os.environ.get("MIDAS_WINDOWS_SIGNING"):
        problems.append("MIDAS_WINDOWS_SIGNING is not set: the Windows installers would be unsigned")
    if problems:
        raise SystemExit("\n".join(problems))


def lists(folder):
    for name, (package, target) in RUST.items():
        script("sbom.py", "rust", "--package", package, "--target", target, "--output", folder / f"{name}.cdx.json")
    for name, command in [("midas-web-panel", "panel"), ("midas-server-setup", "bundled")]:
        script("sbom.py", command, "--output", folder / f"{name}.cdx.json")
    script("sbom.py", "notices", "--output", folder / "THIRD-PARTY-NOTICES.txt", "--panel",
           *(f"{package}={target}" for package, target in RUST.values()))


def windows(folder):
    folder.mkdir(parents=True, exist_ok=True)
    signer = []
    # The settings only name the key; see docs/kodalairas.md.
    if settings := os.environ.get("MIDAS_WINDOWS_SIGNING"):
        path = pathlib.Path("target/signing.json").resolve()
        path.parent.mkdir(exist_ok=True)
        path.write_text(json.dumps(json.loads(settings)), encoding="utf-8")
        signer = ["--signing", path]
    subprocess.run(["cargo", "build", "--release", "--locked", "-p", "midas-server", "-p", "midas-agent-windows", "--bins"],
                   check=True)
    mark = "" if signer else "-unsigned"
    script("build-windows-setup.py", "--programs", "target/release",
           "--output", folder / f"midas-server-setup-{version()}{mark}.exe", *signer)
    script("build-agent-msi.py", "--programs", "target/release",
           "--output", folder / f"midas-agent-{version()}{mark}.msi", *signer)
    quick = pathlib.Path(shutil.copy("target/release/midas-quick.exe", folder / f"midas-quick-{version()}{mark}.exe"))
    if signer:
        signing.Signer(signer[1]).sign(quick)


def sums(folder):
    lines = []
    for path in sorted(folder.iterdir()):
        if path.name != "SHA256SUMS":
            with open(path, "rb") as file:
                lines.append(f"{hashlib.file_digest(file, 'sha256').hexdigest()}  {path.name}\n")
    (folder / "SHA256SUMS").write_text("".join(lines), encoding="ascii", newline="\n")
    print("".join(lines), end="")


commands = {"ready": ready, "lists": lists, "windows": windows, "sums": sums}
if len(sys.argv) < 2 or sys.argv[1] not in commands:
    raise SystemExit(__doc__)
commands[sys.argv[1]](*(pathlib.Path(one) for one in sys.argv[2:]))
