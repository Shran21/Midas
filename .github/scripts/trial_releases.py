"""Agent releases for the installation trials: signed with a key that exists only for this run,
put on the server as an administrator's upload would, and followed on a real agent."""

import base64
import json
import pathlib
import subprocess
import time

SIGNER = "MIDAS signing trial"


class Publisher:
    def __init__(self, folder, openssl="openssl"):
        self.folder, self.openssl = pathlib.Path(folder), openssl
        self.folder.mkdir(parents=True, exist_ok=True)
        self.key = self.folder / "release-key.pem"
        self.run(openssl, "genpkey", "-algorithm", "ed25519", "-out", self.key)
        self.public = base64.b64encode(
            self.run(openssl, "pkey", "-in", self.key, "-pubout", "-outform", "DER")[-32:]).decode()

    @staticmethod
    def run(*command):
        return subprocess.run([str(part) for part in command], check=True, stdout=subprocess.PIPE).stdout

    def release(self, tool, version, packages, output):
        """The description, signed outside the tool, sealed and checked by it."""
        work = self.folder / f"release-{version}"
        self.run(tool, "describe", "--version", version, "--rollback-to", "0.1.0",
                 "--created-at", time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "--output", work, *packages)
        self.run(self.openssl, "pkeyutl", "-sign", "-rawin", "-inkey", self.key,
                 "-in", work / "release.to-sign", "-out", work / "release.sig")
        self.run(tool, "seal", "--description", work / "release.json", "--signature", work / "release.sig",
                 "--key", self.public, "--output", output)


def rows(signed, stage):
    release = json.loads(signed["release"])
    version = release["version"]
    text = ("INSERT INTO midas.operators (id, login, display_name) VALUES (gen_random_uuid(), 'trial', 'Trial') "
            "ON CONFLICT DO NOTHING;\n"
            "INSERT INTO midas.agent_releases (version, rank, release, signature, stage, created_by) "
            f"SELECT '{version}', ARRAY[{version.replace('.', ', ')}], $trial${signed['release']}$trial$, "
            f"'{signed['signature']}', '{stage}', id FROM midas.operators WHERE login = 'trial';\n")
    for package in release["packages"]:
        text += ("INSERT INTO midas.agent_release_files (version, platform, name, size, sha256, ready) VALUES "
                 f"('{version}', '{package['platform']}', '{package['name']}', {package['size']}, "
                 f"'\\x{package['sha256']}', true);\n")
    return text


def follow(folder, foreign, device, sql, store, say):
    """`device` names the one agent this is about, `store` puts a package file where the server keeps them, `sql` asks its database."""
    folder = pathlib.Path(folder)

    def publish(file, stage):
        signed = json.loads(file.read_text(encoding="utf-8"))
        for package in json.loads(signed["release"])["packages"]:
            store(folder / package["name"], package["sha256"])
        sql(rows(signed, stage))

    def wait(statement, expected, seconds):
        for _ in range(seconds):
            found = sql(statement)
            if found == expected:
                return
            time.sleep(1)
        details = sql("SELECT u.*, d.agent_version FROM midas.agent_updates u JOIN midas.devices d ON d.id = u.device_id")
        raise RuntimeError(f"{statement}\ngave {found!r} instead of {expected!r}; attempts:\n{details}")

    version = f"SELECT agent_version FROM midas.devices WHERE name = '{device}' AND agent_package <> ''"
    attempt = "SELECT concat_ws(' ', status, reason) FROM midas.agent_updates WHERE version = '{}'"
    wait(version, "0.1.0", 120)
    publish(folder / "0.1.0.release", "ready")
    publish(folder / "0.1.1.release", "all")
    wait(attempt.format("0.1.1"), "done", 300)
    wait(version, "0.1.1", 10)
    say("the agent replaced itself with a newer one")

    publish(foreign, "all")
    wait(attempt.format("0.2.0"), "refused signature", 150)
    sql("UPDATE midas.agent_releases SET stage = 'stopped' WHERE version = '0.2.0'")
    say("the agent refused a release of somebody else, which the server had passed on")

    # It starts, but it never gets through to the server.
    sql("INSERT INTO midas.policy_values (tenant_id, level, scope_id, key, value, updated_by) "
        "SELECT t.id, 'tenant', t.id, 'agent.ring', 0, o.id FROM midas.tenants t, midas.operators o WHERE o.login = 'trial'")
    publish(folder / "0.1.2.release", "test")
    wait(attempt.format("0.1.2"), "returned unproven", 600)
    wait("SELECT stage || ' ' || stopped_reason FROM midas.agent_releases WHERE version = '0.1.2'", "stopped failures", 10)
    wait(version, "0.1.1", 10)
    say("a release that did not work gave way to the old agent, and it goes no further")
