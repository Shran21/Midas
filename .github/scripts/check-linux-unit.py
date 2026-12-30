"""Fails when the exposure score of a MIDAS systemd unit rises above its limit."""

import pathlib
import re
import subprocess
import sys

# The server may bind port 443, which its unit has to pay for with a capability.
UNITS = {
    "agent/agent-linux/packaging/midas-agent.service": 3.0,
    "server/packaging/midas-server.service": 3.0,
}

for unit, limit in UNITS.items():
    result = subprocess.run(
        ["systemd-analyze", "security", "--offline=yes", "--no-pager", unit],
        capture_output=True,
        text=True,
    )
    print(result.stdout)
    print(result.stderr, file=sys.stderr)
    match = re.search(r"Overall exposure level for \S+: (\d+(?:\.\d+)?)", result.stdout + result.stderr)
    if not match:
        raise SystemExit(f"systemd-analyze did not report an exposure level for {unit}")
    score = float(match.group(1))
    print(f"{unit}: exposure {score} (limit {limit})")
    if score > limit:
        raise SystemExit(f"{unit}: exposure {score} exceeds {limit}")
binary = pathlib.Path("target/release/midas-agent-linux")
started = subprocess.run([str(binary), "--help"], capture_output=True, text=True)
if started.returncode != 0 or "enroll" not in started.stdout:
    raise SystemExit("the release agent binary does not start")
