"""Writes every bill of materials and has CycloneDX's own tool check them."""

import hashlib
import json
import pathlib
import stat
import subprocess
import sys
import tempfile

from download import fetch

TOOL = ("https://github.com/CycloneDX/cyclonedx-cli/releases/download/v0.33.1/cyclonedx-linux-x64",
        "bfc8b2538da86fe239bc53658bbb63c1c8c510a293c1e6891aa5bea5d3c58746")
SCRIPTS = pathlib.Path(__file__).resolve().parent

with tempfile.TemporaryDirectory(prefix="midas-sbom-") as folder:
    folder = pathlib.Path(folder)
    content = fetch(TOOL[0])
    if hashlib.sha256(content).hexdigest() != TOOL[1]:
        raise SystemExit("cyclonedx-cli: checksum mismatch")
    tool = folder / "cyclonedx"
    tool.write_bytes(content)
    tool.chmod(stat.S_IRWXU)
    subprocess.run([sys.executable, str(SCRIPTS / "release-files.py"), "lists", str(folder)], check=True)
    files = sorted(folder.glob("*.cdx.json"))
    assert len(files) == 7, files
    for file in files:
        subprocess.run([tool, "validate", "--input-file", file, "--input-version", "v1_6", "--fail-on-errors"], check=True)
        listed = json.loads(file.read_text(encoding="utf-8"))
        known = {one["bom-ref"] for one in listed["components"]} | {listed["metadata"]["component"]["bom-ref"]}
        for entry in listed["dependencies"]:
            assert entry["ref"] in known and set(entry["dependsOn"]) <= known, (file.name, entry)
    server = json.loads((folder / "midas-server-linux.cdx.json").read_text(encoding="utf-8"))
    shipped = {one["name"] for one in server["components"] if one["scope"] == "required"}
    # A few we know for certain, and one that only the tests use.
    assert {"OpenSSL", "Noto Sans", "ring", "rustls", "sqlx-postgres", "rustls-acme"} <= shipped, sorted(shipped)
    assert not {"webauthn-authenticator-rs", "midas-agent-core"} & {one["name"] for one in server["components"]}
    desktop = json.loads((folder / "midas-agent-linux-desktop.cdx.json").read_text(encoding="utf-8"))
    assert {"gtk4", "gstreamer", "x11rb"} <= {one["name"] for one in desktop["components"] if one["scope"] == "required"}
    notices = (folder / "THIRD-PARTY-NOTICES.txt").read_text(encoding="utf-8")
    assert "react 19" in notices and "OpenSSL 3" in notices and "Mozilla Public License" in notices and "SIL OPEN FONT LICENSE" in notices.upper()
print("every bill of materials is valid and closed")
