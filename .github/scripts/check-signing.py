"""Tries the signing step on a throwaway CI machine: a certificate whose key cannot be exported,
trusted only here, and files that must not pass. Writes the settings the package builds use."""

import json
import os
import pathlib
import shutil
import subprocess
import sys

import signing

PUBLISHER = "CN=MIDAS signing trial"
if os.environ.get("GITHUB_ACTIONS") != "true":
    raise SystemExit("this trial adds a certificate to the machine and runs only on CI machines")
os.environ.pop("PSModulePath", None)
settings, sample = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
work = settings.parent / "signing-trial"
work.mkdir(parents=True, exist_ok=True)


def powershell(script):
    return subprocess.run(["powershell", "-NoProfile", "-Command", f"$ErrorActionPreference = 'Stop'; {script}"],
                          capture_output=True, text=True, check=True).stdout.strip()


def refused(what, reason, act):
    try:
        act()
    except SystemExit as error:
        if reason not in str(error):
            raise RuntimeError(f"{what} was refused for another reason: {error}") from error
        print(f"refused as it should be: {what}")
        return
    raise RuntimeError(f"{what} was accepted")


thumbprint = powershell(
    f"$c = New-SelfSignedCertificate -Type CodeSigningCert -Subject '{PUBLISHER}' -KeyExportPolicy NonExportable "
    "-CertStoreLocation Cert:\\CurrentUser\\My -NotAfter (Get-Date).AddDays(2); "
    f"Export-Certificate -Cert $c -FilePath '{work}\\trial.cer' | Out-Null; "
    f"Import-Certificate -FilePath '{work}\\trial.cer' -CertStoreLocation Cert:\\LocalMachine\\Root | Out-Null; "
    "$c.Thumbprint")
about = {"key": ["/sha1", thumbprint], "timestamp": "http://timestamp.digicert.com", "publisher": PUBLISHER}
settings.write_text(json.dumps(about), encoding="utf-8")

unsigned, signed, changed = (work / f"{name}.exe" for name in ("unsigned", "signed", "changed"))
shutil.copy(sample, unsigned)
shutil.copy(sample, signed)
signing.Signer(settings).sign(signed)
data = bytearray(signed.read_bytes())
data[len(data) // 2] ^= 1
changed.write_bytes(data)
refused("a file without a signature", "NotSigned", lambda: signing.verify(PUBLISHER, unsigned))
refused("a file changed after signing", "HashMismatch", lambda: signing.verify(PUBLISHER, changed))
refused("another publisher", "is not signed as expected", lambda: signing.verify("CN=Somebody else", signed))
for key, reason in [(["/f", "key.pfx", "/p", "secret"], "named, not handed over"), (["/a"], "named, not handed over")]:
    settings.with_suffix(".bad.json").write_text(json.dumps(about | {"key": key}), encoding="utf-8")
    refused(f"the key options {key[0]}", reason, lambda: signing.Signer(settings.with_suffix(".bad.json")))
settings.with_suffix(".bad.json").write_text(json.dumps(about | {"timestamp": ""}), encoding="utf-8")
refused("a signature without a time", "timestamp", lambda: signing.Signer(settings.with_suffix(".bad.json")))
settings.with_suffix(".bad.json").unlink()
exported = subprocess.run(["powershell", "-NoProfile", "-Command",
                           f"$p = ConvertTo-SecureString trial -AsPlainText -Force; Export-PfxCertificate -Cert "
                           f"Cert:\\CurrentUser\\My\\{thumbprint} -FilePath '{work}\\key.pfx' -Password $p"],
                          capture_output=True, text=True)
if exported.returncode == 0 and (work / "key.pfx").exists():
    raise RuntimeError("the signing key could be exported")
print("the key cannot be exported")
# Another machine of the trial has to trust it as well.
shutil.copy(work / "trial.cer", settings.with_suffix(".cer"))
shutil.rmtree(work)
