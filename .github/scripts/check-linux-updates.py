"""Runs the package update helper against real repositories in throwaway containers.

Older images are pinned, so updates are always waiting for them.
"""

import json
import pathlib
import subprocess

BINARY = pathlib.Path("target/release/midas-agent-linux").resolve()
CONFIG = json.dumps({
    "server": "midas.example.com",
    "port": 8444,
    "enrollment_port": 443,
    "server_ca": "-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n",
    "kind": "server",
    "name": "container",
    "updates": True,
})
# The release binary needs the C library of the build machine or a newer one.
IMAGES = {
    "debian:trixie-20250811": "dpkg-query -W -f '${Version}' ",
    "ubuntu:noble-20240605": "dpkg-query -W -f '${Version}' ",
    "rockylinux/rockylinux:10.0": "rpm -q --qf '%{EPOCHNUM}:%{VERSION}-%{RELEASE}' ",
}


def docker(*arguments, text=None, check=True):
    result = subprocess.run(["docker", *arguments], input=text, capture_output=True, text=True)
    if check and result.returncode:
        raise SystemExit(f"docker {arguments[0]} failed: {result.stdout[-2000:]}{result.stderr[-4000:]}")
    return result


def trial(image, version_of):
    docker("pull", "-q", image)
    container = docker("run", "-d", "-v", f"{BINARY}:/usr/bin/midas-agent:ro", image,
                       "sleep", "3600").stdout.strip()

    def shell(command, text=None, check=True):
        return docker("exec", "-i", container, "sh", "-c", command, text=text, check=check)

    def ask(request, check=True):
        return shell("/usr/bin/midas-agent updates-helper", json.dumps(request) + "\n", check)

    def installed(offer):
        found = shell(version_of + offer["package"], check=False).stdout.strip()
        return found.removeprefix("0:")

    try:
        search = {"op": "search"}
        assert ask(search, check=False).stdout == "", "works without a configuration"
        shell("mkdir -p /etc/midas-agent && cat > /etc/midas-agent/config.json", CONFIG)
        shell("chmod 666 /etc/midas-agent/config.json")
        assert ask(search, check=False).stdout == "", "trusts a configuration anybody can write"
        shell("chmod 640 /etc/midas-agent/config.json")
        assert ask({"op": "install", "packages": [{"package": "-y", "version": "1"}]},
                   check=False).stdout == "", "takes an option for a package"

        found = json.loads(ask(search).stdout)
        assert found["failed"] is None, found
        offers = found["offers"]
        assert offers, "an old image has updates"
        security = sum(offer["security"] for offer in offers)
        print(f"{image}: {len(offers)} updates, {security} for security")

        named = [{key: offer[key] for key in ("package", "version")} for offer in offers]
        gone = {"package": named[0]["package"], "version": "0.0.1-1"}
        assert json.loads(ask({"op": "install", "packages": [gone]}).stdout)["outcomes"] == ["not_offered"]

        # One by one: each is either installed alone or left exactly as it was.
        single = more = 0
        for offer, one in zip(offers, named):
            before = installed(offer)
            answer = json.loads(ask({"op": "install", "packages": [one]}).stdout)
            assert answer["failed"] is None, (one, answer)
            outcome, now = answer["outcomes"][0], installed(offer)
            if outcome == "installed":
                assert now == offer["version"], (one, now)
                single += 1
            elif outcome == "needs_more":
                assert now == before, (one, before, now)
                more += 1
            else:
                raise SystemExit(f"{image}: {one} {answer}")
            if single and more or single + more == 12:
                break
        assert single, "no update could be installed alone"
        print(f"{image}: {single} installed alone, {more} refused because more was needed")

        rest = json.loads(ask(search).stdout)["offers"]
        named = [{key: offer[key] for key in ("package", "version")} for offer in rest]
        if named:
            answer = json.loads(ask({"op": "install", "packages": named}).stdout)
            assert set(answer["outcomes"]) == {"installed"}, answer
            for offer in rest:
                assert installed(offer) == offer["version"], offer
        assert json.loads(ask(search).stdout)["offers"] == [], "nothing is left"
        print(f"{image}: all {len(named)} others installed together")
    finally:
        docker("rm", "-f", container, check=False)


for image, version_of in IMAGES.items():
    trial(image, version_of)
