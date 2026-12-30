"""Signs MIDAS's own Windows programs and checks the result.

The key never comes near this script: the settings only name it, either in a certificate store
or token, or in a signing service that SignTool reaches through its own library.

    {
      "key": ["/sha1", "<thumbprint>"],
      "timestamp": "http://timestamp.acs.microsoft.com",
      "publisher": "CN=..., O=..."
    }

For Azure Artifact Signing `key` is ["/dlib", "<Azure.CodeSigning.Dlib.dll>", "/dmdf",
"<metadata.json>"].

    signing.py verify --publisher <subject> <file>...
"""

import argparse
import json
import os
import pathlib
import re
import subprocess

DESCRIPTION = "MIDAS"
ADDRESS = "https://github.com/Shran21/Midas"
# A key in a file could be copied, so SignTool's options for that are not passed on.
ALLOWED = {"/sha1", "/s", "/sm", "/n", "/dlib", "/dmdf"}


class Signer:
    def __init__(self, settings):
        about = json.loads(pathlib.Path(settings).read_text(encoding="utf-8"))
        self.key = [str(part) for part in about["key"]]
        self.timestamp, self.publisher = about["timestamp"], about["publisher"]
        options = {part.lower() for part in self.key if part.startswith("/")}
        if not options <= ALLOWED or not options & {"/sha1", "/n", "/dlib"}:
            raise SystemExit(f"the signing key has to be named, not handed over: {sorted(options - ALLOWED)}")
        if not re.match(r"https?://", self.timestamp):
            raise SystemExit("a timestamp server is needed, or the signature ends with its certificate")

    def sign(self, *files):
        run(signtool(), "sign", "/q", "/fd", "SHA256", "/td", "SHA256", "/tr", self.timestamp,
            *self.key, "/d", DESCRIPTION, "/du", ADDRESS, *files)
        verify(self.publisher, *files)


def run(*command):
    result = subprocess.run([str(part) for part in command], capture_output=True, text=True,
                            encoding="utf-8", errors="replace")
    if result.returncode:
        raise SystemExit(f"{pathlib.Path(str(command[0])).name} {command[1]} gave {result.returncode}:\n"
                         f"{result.stdout}{result.stderr}")
    return result.stdout


def signtool():
    kits = pathlib.Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"), "Windows Kits/10/bin")
    found = sorted(kits.glob("10.*/x64/signtool.exe"),
                   key=lambda path: [int(part) for part in path.parts[-3].split(".")])
    if not found:
        raise SystemExit("the Windows SDK with SignTool is missing")
    return found[-1]


def verify(publisher, *files):
    """Valid, from this very publisher, and stamped with a time."""
    environment = {name: value for name, value in os.environ.items() if name.upper() != "PSMODULEPATH"}
    for file in files:
        path = str(pathlib.Path(file).resolve()).replace("'", "''")
        script = (f"$s = Get-AuthenticodeSignature -LiteralPath '{path}'; "
                  "@{status = \"$($s.Status)\"; subject = \"$($s.SignerCertificate.Subject)\"; "
                  "stamped = [bool]$s.TimeStamperCertificate} | ConvertTo-Json -Compress")
        about = json.loads(subprocess.run(["powershell", "-NoProfile", "-Command", script], env=environment,
                                          capture_output=True, text=True, check=True).stdout)
        if about != {"status": "Valid", "subject": publisher, "stamped": True}:
            raise SystemExit(f"{pathlib.Path(file).name} is not signed as expected: {about}")


if __name__ == "__main__":
    arguments = argparse.ArgumentParser()
    commands = arguments.add_subparsers(dest="command", required=True)
    checking = commands.add_parser("verify")
    checking.add_argument("--publisher", required=True)
    checking.add_argument("files", nargs="+")
    options = arguments.parse_args()
    verify(options.publisher, *options.files)
    print(f"{len(options.files)} files signed by {options.publisher}")
