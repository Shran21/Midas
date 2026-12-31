"""Installs and upgrades the whole server on every supported Linux system.

Each system runs with its own systemd in a throwaway container and gets its packages from a
signed trial repository; PostgreSQL and eturnal come from their real ones. In the middle a second
machine takes over from an encrypted backup, with two real agents. Only for CI.
"""

import concurrent.futures
import hashlib
import json
import os
import pathlib
import re
import secrets
import shlex
import subprocess
import sys
import tarfile
import tempfile
import time

import trial_certificates
import trial_customer
import trial_releases
import trial_versions
from download import fetch

SYSTEMS = {
    "debian:12": "apt",
    "debian:13": "apt",
    "ubuntu:24.04": "apt",
    "ubuntu:26.04": "apt",
    "rockylinux/rockylinux:9": "dnf",
    "rockylinux/rockylinux:10": "dnf",
}
APT_BASE = """FROM {image}
RUN apt-get update && apt-get install -y --no-install-recommends systemd systemd-sysv dbus procps \\
    && rm -f /usr/sbin/policy-rc.d
CMD ["/sbin/init"]
"""
DNF_BASE = """FROM {image}
RUN dnf install -y systemd procps-ng
CMD ["/sbin/init"]
"""
# The reference implementation of the format, which has to open our backups without MIDAS.
AGE = ("https://github.com/FiloSottile/age/releases/download/v1.4.0/age-v1.4.0-linux-amd64.tar.gz",
       "63d2f666efd5456eff86c956449ecb322f2b6eb6c5a5af4714ebb318650867cd")
NAMES = ["midas.example.test", "agents.example.test", "relay.example.test"]
work = pathlib.Path(tempfile.mkdtemp(prefix="midas-install-"))
root = pathlib.Path.cwd()


def run(*command, check=True, **options):
    result = subprocess.run([str(part) for part in command], capture_output=True, text=True, **options)
    if check and result.returncode:
        raise RuntimeError(f"{command[:4]} failed:\n{result.stdout[-6000:]}\n{result.stderr[-6000:]}")
    return result


def build_packages():
    """The current version, one with a further migration and one whose migration fails."""
    packages = work / "packages"
    publisher, stranger = (trial_releases.Publisher(work / name) for name in ("publisher", "stranger"))
    os.environ["MIDAS_RELEASE_KEYS"] = publisher.public
    run("cargo", "build", "--locked", "-p", "midas-release")
    build = [sys.executable, root / ".github/scripts/build-packages.py", "--output", packages,
             "--target", root / "target/portable"]
    subprocess.run([str(part) for part in build], check=True)
    yield "0.1.0", packages
    for version in trial_versions.LATER:
        source = trial_versions.make(version, work / f"source-{version}")
        subprocess.run([str(part) for part in build + ["--source", source]], check=True)
        yield version, packages
    # The agents take their updates from here.
    tool = root / "target/debug/midas-release"
    for version in ["0.1.0", *trial_versions.LATER]:
        agents = [next(packages.glob(f"midas-agent{mark}{version}-1*")) for mark in ("_", "-")]
        publisher.release(tool, version, agents, packages / f"{version}.release")
    stranger.release(tool, "0.2.0", agents, packages / "foreign.release")


def make_repositories():
    os.environ["GNUPGHOME"] = str(work / "gnupg")
    (work / "gnupg").mkdir(mode=0o700)
    run("gpg", "--batch", "--passphrase", "", "--quick-generate-key", "MIDAS trial repository",
        "rsa4096", "sign", "2d")
    listing = run("gpg", "--list-keys", "--with-colons").stdout
    fingerprint = re.search(r"^fpr:+([0-9A-F]{40}):", listing, re.M).group(1)
    for version, packages in build_packages():
        print(run(sys.executable, root / ".github/scripts/build-repository.py", "--packages", packages,
                  "--output", work / f"repository-{version}", "--key", fingerprint).stdout, flush=True)
    return fingerprint


def fetch_age():
    archive = work / "age.tar.gz"
    with open(archive, "w+b") as file:
        fetch(AGE[0], file)
    if hashlib.sha256(archive.read_bytes()).hexdigest() != AGE[1]:
        raise SystemExit("age is not the expected release")
    with tarfile.open(archive) as content:
        content.extractall(work, filter="data")


class Machine:
    def __init__(self, image, family, fingerprint, certificates, second=False):
        self.image, self.family, self.fingerprint = image, family, fingerprint
        self.certificates = certificates
        first = "midas-trial-" + re.sub(r"\W", "-", image)
        self.name = first + ("-second" if second else "")
        self.repository = work / first
        if not second:
            base = APT_BASE if family == "apt" else DNF_BASE
            run("docker", "build", "-t", first, "-", input=base.format(image=image))
            self.offer("0.1.0")
            (work / f"backup-{first}").mkdir()
            (work / f"audit-{first}").mkdir()
        run("docker", "run", "-d", "--name", self.name, "--privileged", "--cgroupns=private",
            "-v", f"{work}/backup-{first}:/mnt/backup", "-v", f"{work}/audit-{first}:/srv/midas-audit",
            "-v", f"{work}/age:/age:ro", "-v", f"{work}/packages:/packages:ro",
            "--tmpfs", "/run", "--tmpfs", "/run/lock", "-e", "container=docker",
            *(f"--add-host={host}:127.0.0.1" for host in NAMES),
            "-v", f"{self.repository}:/repository:ro", "-v", f"{certificates}:/tls:ro", first)
        self.booted()

    def say(self, text):
        print(f"{self.image}: {text}", flush=True)

    def shell(self, command, check=True, text=None):
        return run("docker", "exec", "-i", self.name, "sh", "-c", command, check=check, input=text)

    def booted(self):
        for _ in range(60):
            state = self.shell("systemctl is-system-running", check=False).stdout.strip()
            if state in ("running", "degraded"):
                return
            time.sleep(1)
        raise RuntimeError(f"systemd did not start: {state}")

    def offer(self, version):
        """Swaps the contents of the repository the machine already knows."""
        self.repository.mkdir(exist_ok=True)
        run("rsync", "-a", "--delete", f"{work}/repository-{version}/", f"{self.repository}/")
        run("chmod", "-R", "a+rX", self.repository)

    def refused(self, command, reason):
        result = self.shell(command, check=False)
        output = result.stdout + result.stderr
        if result.returncode == 0 or not re.search(reason, output, re.I):
            raise RuntimeError(f"{command!r} was not refused for {reason!r}:\n{output[-4000:]}")

    def sql(self, statement):
        return self.shell("cd / && runuser -u postgres -- psql -X -At -v ON_ERROR_STOP=1 -d midas -f -",
                          text=statement).stdout.strip()

    def installed(self):
        query = ("dpkg-query -W -f '${Version}' midas-server" if self.family == "apt"
                 else "rpm -q --qf '%{VERSION}-%{RELEASE}' midas-server")
        result = self.shell(query, check=False)
        return result.stdout.strip() if result.returncode == 0 else ""

    def evidence(self, count, clean=True):
        """Waits for the checkpoints in the outside folder and holds the log against them."""
        for _ in range(90):
            if int(self.shell("ls /srv/midas-audit | wc -l").stdout) >= count:
                break
            time.sleep(1)
        assert "ok      audit checkpoints (folder)" in self.shell("midas-setup check", check=False).stdout
        key = self.shell("midas-setup audit key").stdout.strip()
        result = self.shell(f"midas-setup audit verify --checkpoints /srv/midas-audit --key '{key}'", check=False)
        assert (result.returncode == 0) == clean, result.stdout + result.stderr
        return result.stdout

    def settings(self):
        address = run("docker", "inspect", "-f", "{{.NetworkSettings.Networks.bridge.IPAddress}}",
                      self.name).stdout.strip()
        return (f'web_host = "{NAMES[0]}"\nagent_host = "{NAMES[1]}"\n[certificate]\n'
                'cert = "/tls/server.pem"\nkey = "/tls/server.key"\nca = "/tls/ca.pem"\n'
                f'[relay]\nhost = "{NAMES[2]}"\naddress = "{address}"\n'
                '[audit]\nfolder = "/srv/midas-audit"\n[backup]\nfolder = "/mnt/backup"\n')

    def update_agent(self):
        """The installed agent, as its package leaves it, goes through good and bad releases."""
        self.shell("export DEBIAN_FRONTEND=noninteractive; "
                   + ("apt-get install -y --allow-downgrades /packages/midas-agent_0.1.0-1_amd64.deb" if self.family == "apt"
                      else "rpm -U --oldpackage /packages/midas-agent-0.1.0-1.x86_64.rpm"))
        config = json.dumps(self.agent_config("updating"))
        self.shell("cat > /etc/midas-agent/config.json && chgrp midas-agent /etc/midas-agent/config.json "
                   "&& chmod 640 /etc/midas-agent/config.json", text=config)
        self.shell("runuser -u midas-agent -- midas-agent enroll", text=self.token() + "\n")
        self.shell("systemctl restart midas-agent")
        folder = "/var/lib/midas/packages/agent-releases"

        def store(file, sha256):
            self.shell(f"install -o midas -g midas -m 600 '/packages/{file.name}' {folder}/{sha256}")

        # The other two devices of this trial have no package and stay out of it.
        trial_releases.follow(work / "packages", work / "packages/foreign.release", "updating", self.sql, store, self.say)
        query = ("dpkg-query -W -f '${Version}' midas-agent" if self.family == "apt"
                 else "rpm -q --qf '%{VERSION}-%{RELEASE}' midas-agent")
        assert self.shell(query).stdout.startswith("0.1.1"), "another agent is installed"
        assert self.shell("ls /etc/systemd/system/midas-agent-return.timer", check=False).returncode, "the timer stayed"
        self.desktop()
        self.shell("systemctl disable --now midas-agent")

    def desktop(self):
        """The package for graphical desktops opens the agent to them, and closes it when it leaves."""
        def opened():
            alone = self.shell("systemctl show -p PrivateUsers --value midas-agent").stdout.strip()
            listens = self.shell("sleep 3; test -S /run/midas-agent/desktop.sock", check=False).returncode == 0
            assert self.shell("systemctl is-active midas-agent").stdout.strip() == "active"
            return alone, listens

        assert (state := opened()) == ("yes", False), state
        self.shell("export DEBIAN_FRONTEND=noninteractive; "
                   + ("apt-get install -y --no-install-recommends /packages/midas-agent-desktop_0.1.0-1_amd64.deb"
                      if self.family == "apt"
                      else "dnf install -y --nogpgcheck /packages/midas-agent-desktop-0.1.0-1.x86_64.rpm"))
        assert (state := opened()) == ("no", True), state
        # It starts only with every library there.
        assert "midas-agent-desktop 0.1.0" in self.shell("midas-agent-desktop --version").stdout
        self.shell("apt-get remove -y midas-agent-desktop" if self.family == "apt" else "rpm -e midas-agent-desktop")
        assert (state := opened()) == ("yes", False), state
        self.say("the desktop package opens the agent to the user's desktop, and closes it again")

    def agent_config(self, name):
        return {"server": NAMES[1], "port": 8444, "enrollment_port": 443, "kind": "workstation", "name": name,
                "server_ca": pathlib.Path(self.certificates, "ca.pem").read_text(encoding="utf-8")}

    def token(self):
        token = "midas-enroll-" + secrets.token_hex(32)
        digest = hashlib.sha256(b"enrollment-token\0" + token.encode()).hexdigest()
        self.sql("INSERT INTO midas.enrollment_tokens (digest, id, tenant_id, platform, kind, preapproved, expires_at) "
                 f"SELECT '\\x{digest}', gen_random_uuid(), id, 'linux', 'workstation', true, now() + interval '1 hour' "
                 "FROM midas.tenants")
        return token

    def enroll(self, name):
        """A real agent with a token of its own; returns its device."""
        token, config = self.token(), self.agent_config(name)
        self.shell(f"install -d -m 700 /srv/{name}/state && cat > /srv/{name}/config.json", text=json.dumps(config))
        self.shell(f"midas-agent enroll --config /srv/{name}/config.json --state /srv/{name}/state", text=token + "\n")
        return self.sql(f"SELECT id FROM midas.devices WHERE name = '{name}'")

    def agent(self, name, turn):
        self.shell(f"systemd-run --unit={name}-{turn} midas-agent run --config /srv/{name}/config.json "
                   f"--state /srv/{name}/state")

    def connected(self, name, turn, seconds=60):
        for _ in range(seconds):
            if "Connected" in self.shell(f"journalctl -u {name}-{turn} --no-pager", check=False).stdout:
                return True
            time.sleep(1)
        return False

    def move(self, prepare, recovery, server_key, authority):
        """Life goes on after the backup, then a second machine takes over."""
        self.shell("export DEBIAN_FRONTEND=noninteractive; "
                   + ("apt-get" if self.family == "apt" else "dnf") + " install -y midas-agent")
        devices = {name: self.enroll(name) for name in ["kept", "revoked"]}
        for name in devices:
            self.agent(name, 1)
        assert all(self.connected(name, 1) for name in devices), "the agents did not connect"
        assert self.shell("systemctl is-active midas-backup.timer").stdout.strip() == "active"
        self.shell("systemctl start midas-backup.service")
        newest = self.shell("ls /mnt/backup/midas-backup-*.age | tail -n 1").stdout.strip()
        self.shell("cat > /root/recovery.key", text=recovery + "\n")
        listing = self.shell(f"/age/age -d -i /root/recovery.key {newest} | tar -t").stdout.split()
        assert {"database.dump", "config/secrets/agent-ca.key", "contents.json"} <= set(listing), listing
        assert not [name for name in listing if "password" in name], listing
        self.sql(f"UPDATE midas.devices SET enrollment = 'revoked' WHERE id = '{devices['revoked']}'; "
                 f"UPDATE midas.agent_credentials SET revoked_at = now() WHERE device_id = '{devices['revoked']}'")
        for _ in range(90):
            if self.shell("ls /mnt/backup/revoked/*.json", check=False).returncode == 0:
                break
            time.sleep(1)
        self.shell("systemctl stop midas-server " + " ".join(f"{name}-1" for name in devices))

        second = Machine(self.image, self.family, self.fingerprint, self.certificates, second=True)
        try:
            second.shell(prepare)
            second.shell("cat > /root/setup.toml", text=second.settings())
            second.shell("cat > /root/recovery.key", text=recovery + "\n")
            restore = f"midas-setup restore --from {newest} --key-file /root/recovery.key --config /root/setup.toml "
            other = self.shell("openssl rand -base64 32", check=False).stdout.strip() or "A" * 43 + "="
            second.refused(restore + f"--signed-by '{other}'", "not made by the server")
            assert second.shell("systemctl is-active midas-server", check=False).stdout.strip() != "active"
            second.shell(restore + f"--signed-by '{server_key}'")
            second.healthy("0.1.1")
            second.refused(restore + f"--signed-by '{server_key}'", "already set up")
            for file in ["agent-ca.pem", "secrets/agent-ca.key", "secrets/auth.key", "secrets/audit.key"]:
                line = second.shell(f"sha256sum /etc/midas/{file}").stdout.strip()
                assert line in authority, f"{file} is another one"
            assert second.sql("SELECT name FROM midas.tenants") == "Trial"
            assert second.sql("SELECT count(*) FROM midas.emergency_stops WHERE tenant_id IS NULL AND lifted_at IS NULL") == "1"
            address = run("docker", "inspect", "-f", "{{.NetworkSettings.Networks.bridge.IPAddress}}",
                          second.name).stdout.strip()
            hosts = "sed 's/^[0-9.]*\\([ \\t]*agents.example.test\\)/ADDRESS\\1/' /etc/hosts > /tmp/hosts && cat /tmp/hosts > /etc/hosts"
            self.shell(hosts.replace("ADDRESS", address))
            for name in devices:
                self.agent(name, 2)
            assert self.connected("kept", 2), "the known agent did not return"
            assert not self.connected("revoked", 2, seconds=20), "the revoked agent came back"
            verify = f"midas-setup audit verify --checkpoints /srv/midas-audit --key '{server_key}'"
            for _ in range(90):
                result = second.shell(verify, check=False).stdout
                if "SET BACK" in result:
                    break
                time.sleep(1)
            number = re.search(r"^SET BACK +checkpoint (\d+) ", result, re.M).group(1)
            second.refused(verify, "SET BACK")
            second.shell(f"{verify} --restored {number}")
            trial_customer.leave(lambda *arguments: second.shell(shlex.join(["midas-setup", *arguments])).stdout,
                                 lambda arguments, reason: second.refused(shlex.join(["midas-setup", *arguments]), reason),
                                 lambda file: second.shell(f"cat {file}").stdout, "/root/customer.jsonl", second.sql,
                                 [*shlex.split(verify)[1:], "--restored", number], self.say)
            assert second.shell("stat -c '%U:%G %a' /root/customer.jsonl").stdout.strip() == "root:root 600"
            second.healthy("0.1.1")
            self.shell(hosts.replace("ADDRESS", "127.0.0.1"))
            self.shell("systemctl stop " + " ".join(f"{name}-2" for name in devices))
            self.shell(f"rm /srv/midas-audit/midas-audit-{int(number):09}.json && systemctl start midas-server")
        except Exception:
            second.diagnose()
            raise
        finally:
            run("docker", "rm", "-f", second.name, check=False)
        self.say("a second machine took over from the backup; the revoked agent stayed out")

    def healthy(self, version):
        assert self.installed().startswith(version), self.installed()
        assert self.shell("systemctl is-active midas-server").stdout.strip() == "active"
        report = self.shell("midas-setup check").stdout
        for part in ["database", "web panel", "agents' listener", "relay", "backup", "notes of revocations"]:
            assert re.search(rf"^ok +{part}$", report, re.M), report
        page = self.shell("curl -fsS --cacert /tls/ca.pem https://midas.example.test/").stdout
        assert '<div id="root">' in page, page

    def trial(self):
        started = time.monotonic()
        script = "sh /repository/install-server.sh --repository file:///repository --fingerprint "
        self.refused(script + "0" * 40, "not the expected one")
        self.refused(script.replace("file:///", "http://") + self.fingerprint, "must be an https")
        for package in [*self.repository.glob("apt/pool/main/midas-server_*"),
                        *self.repository.glob("rpm/midas-server-*")]:
            with open(package, "r+b") as file:
                file.seek(-64, os.SEEK_END)
                byte = file.read(1)
                file.seek(-64, os.SEEK_END)
                file.write(bytes([byte[0] ^ 1]))
        self.refused(script + self.fingerprint, "hash sum mismatch|unexpected|checksum|signature|digest")
        assert not self.installed(), "a tampered package got installed"
        self.offer("0.1.0")
        self.shell(script + self.fingerprint)
        self.say(f"packages installed after {time.monotonic() - started:.0f} s")

        settings = self.settings()
        self.shell("install -d -o root -g midas -m 770 /srv/midas-audit")
        install = "midas-setup install --config /root/setup.toml"
        self.shell("cat > /root/setup.toml", text=settings.replace("server.", "other."))
        self.refused(install, "does not cover midas.example.test")
        assert self.shell("systemctl is-active midas-server", check=False).stdout.strip() != "active"
        self.shell("cat > /root/setup.toml", text=settings)
        said = [self.shell(install).stdout for _ in range(2)]
        links = [re.search(r"^https://midas\.example\.test/#setup=[0-9a-f]{64}$", text, re.M).group()
                 for text in said]
        assert links[0] != links[1]
        recovery = re.search(r"^ +recovery key: (AGE-SECRET-KEY-1[0-9A-Z]+)$", said[0], re.M).group(1)
        server_key = re.search(r"^ +server's key: (\S+)$", said[0], re.M).group(1)
        assert "AGE-SECRET-KEY" not in said[1], "the key is shown only once"
        assert self.shell("grep -r AGE-SECRET-KEY /etc/midas /var/lib/midas", check=False).returncode == 1
        self.healthy("0.1.0")
        for file, owner in {"server.env": "root:root 600", "secrets/migrate.password": "root:root 600",
                            "secrets/auth.key": "midas:midas 400", "secrets/tls.key": "midas:midas 400",
                            "secrets/agent-ca.key": "midas:midas 400"}.items():
            found = self.shell(f"stat -c '%U:%G %a' /etc/midas/{file}").stdout.strip()
            assert found == owner, (file, found)
        assert self.sql("SELECT count(*) FROM pg_authid WHERE rolname LIKE 'midas_%' AND rolcanlogin "
                        "AND rolpassword LIKE 'SCRAM-SHA-256$%'") == "2"
        self.sql("INSERT INTO midas.tenants (id, name) VALUES (gen_random_uuid(), 'Trial')")
        authority = self.shell("sha256sum /etc/midas/agent-ca.pem /etc/midas/secrets/*").stdout
        self.sql("INSERT INTO midas.tenant_audit (tenant_id, action, outcome, details) "
                 "SELECT id, 'device.refresh', 'success', '{}' FROM midas.tenants, generate_series(1, 5)")
        self.evidence(1)
        self.say("installed, configured and checked")

        run("docker", "restart", self.name)
        self.booted()
        for _ in range(30):
            if self.shell("midas-setup check", check=False).returncode == 0:
                break
            time.sleep(1)
        self.healthy("0.1.0")
        self.say("back after a restart of the machine")

        upgrade = ("apt-get update && apt-get install -y midas-server" if self.family == "apt"
                   else "dnf upgrade -y --refresh midas-server")
        backups = "ls /var/backups/midas/midas-*.dump | wc -l"
        self.offer("0.1.1")
        self.shell("export DEBIAN_FRONTEND=noninteractive; " + upgrade)
        self.healthy("0.1.1")
        assert self.sql("SELECT to_regclass('midas.installer_trial') IS NOT NULL") == "t"
        assert self.sql("SELECT name FROM midas.tenants") == "Trial"
        assert self.shell(backups).stdout.strip() == "1"
        assert self.shell("sha256sum /etc/midas/agent-ca.pem /etc/midas/secrets/*").stdout == authority
        self.say("upgraded with a migration and a backup")
        self.move(script + self.fingerprint, recovery, server_key, authority)
        self.update_agent()

        self.offer("0.1.2")
        broken = self.shell("export DEBIAN_FRONTEND=noninteractive; " + upgrade, check=False)
        output = broken.stdout + broken.stderr
        assert "division by zero" in output and "is unchanged" in output, output[-4000:]
        assert self.family != "apt" or broken.returncode, "apt did not notice the failure"
        assert self.shell("systemctl is-active midas-server", check=False).stdout.strip() == "inactive"
        assert self.sql("SELECT to_regclass('midas.half_done') IS NULL") == "t"
        back = ("apt-get install -y --allow-downgrades midas-server=0.1.1-1" if self.family == "apt"
                else "dnf downgrade -y midas-server-0.1.1")
        self.shell("export DEBIAN_FRONTEND=noninteractive; " + back)
        self.healthy("0.1.1")
        assert self.sql("SELECT name FROM midas.tenants") == "Trial"
        self.evidence(1)
        self.sql("ALTER TABLE midas.tenant_audit DISABLE TRIGGER audit_immutable; "
                 "DELETE FROM midas.tenant_audit WHERE sequence > 3; "
                 "ALTER TABLE midas.tenant_audit ENABLE TRIGGER audit_immutable")
        assert "CUT SHORT" in self.evidence(1, clean=False)
        self.say(f"went back after a failed upgrade, and a shortened log was noticed; "
                 f"{time.monotonic() - started:.0f} s in all")

    def diagnose(self):
        for command in ["systemctl --failed --no-pager", "ls -la /mnt/backup /mnt/backup/revoked",
                        "journalctl -b --no-pager -n 60 -u midas-agent -u midas-agent-install -u midas-agent-return",
                        "ls -la /var/lib/midas-agent-update /usr/local/libexec",
                        "journalctl -b --no-pager -n 120",
                        "ls -la /etc/midas /etc/midas/secrets /etc/eturnal.yml"]:
            result = self.shell(command, check=False)
            print(f"--- {self.image}: {command}\n{result.stdout[-9000:]}{result.stderr[-2000:]}", flush=True)


def attempt(image, family, fingerprint, certificates):
    machine = None
    try:
        machine = Machine(image, family, fingerprint, certificates)
        machine.trial()
        return None
    except Exception as error:  # every system is reported, not only the first that fails
        print(f"=== {image} FAILED: {type(error).__name__}: {error}", flush=True)
        if machine:
            machine.diagnose()
        return image
    finally:
        run("docker", "rm", "-f", "midas-trial-" + re.sub(r"\W", "-", image), check=False)


if os.environ.get("GITHUB_ACTIONS") != "true":
    raise SystemExit("this trial installs whole systems and runs only on CI machines")
key = make_repositories()
fetch_age()
tls = trial_certificates.make(work / "tls", NAMES[:2])
with concurrent.futures.ThreadPoolExecutor(3) as pool:
    failed = [image for image in pool.map(
        lambda system: attempt(*system, key, tls), SYSTEMS.items()) if image]
if failed:
    raise SystemExit("failed: " + ", ".join(failed))
